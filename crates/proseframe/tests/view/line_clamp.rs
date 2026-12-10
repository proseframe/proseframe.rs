use crate::view::view_rig::docs::paragraphs;
use proseframe::adapter::front_end::paint::Step;
use proseframe::view::Rect;
use proseframe::view::fit::{ClampTransition, ELLIPSIS, FitContent, LineClamp, Sizing};
use proseframe::view::test_host::{Drawn, TestHost};

const PADDING: f32 = 40.0;
const ROW: f32 = 20.0;
const GAP: f32 = 10.0;
const ADVANCE: f32 = 10.0;

fn clamped(texts: &[&str], width: f32, clamp: Option<LineClamp>) -> TestHost {
    let mut host = TestHost::new(paragraphs(texts));
    host.size = (width, 10_000.0);
    let fit = match clamp {
        Some(clamp) => FitContent::new().line_clamp(clamp),
        None => FitContent::new(),
    };
    host.set_sizing(Sizing::FitContent(fit));
    host
}

const FOUR_ROWS: &str = "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll";

#[test]
fn a_clamp_shows_its_first_lines_and_says_it_cut_the_rest() {
    let whole = clamped(&[FOUR_ROWS], 250.0, None).measure(250.0);
    assert_eq!(whole.height, PADDING + 4.0 * ROW + PADDING);
    assert!(!whole.truncated);

    let mut host = clamped(&[FOUR_ROWS], 250.0, Some(LineClamp::new(2)));
    let fitted = host.measure(250.0);
    assert!(fitted.truncated);
    assert_eq!(fitted.height, PADDING + 2.0 * ROW + PADDING);
    assert_eq!(
        fitted.content_height, whole.height,
        "the whole content is still laid out"
    );
    assert!(!fitted.scrolls());
    let prepared = host.prepare();
    assert_eq!(
        prepared.fitted,
        Some(fitted),
        "a frame fits as the measurement did"
    );
    assert_eq!(host.frame_state().max_scroll(), 0.0);
    let last = fitted.last_line.unwrap();
    assert_eq!((last.top, last.height), (PADDING + ROW, ROW));
}

#[test]
fn a_clamp_that_cuts_nothing_changes_nothing() {
    let mut whole = clamped(&[FOUR_ROWS], 250.0, None);
    let mut host = clamped(
        &[FOUR_ROWS],
        250.0,
        Some(LineClamp::new(4).trailing_room(60.0)),
    );
    let fitted = host.measure(250.0);
    assert!(!fitted.truncated);
    assert_eq!(fitted, whole.measure(250.0));
    assert_eq!(host.draw(), whole.draw());
    let last = fitted.last_line.unwrap();
    assert_eq!(last.top, PADDING + 3.0 * ROW);
    assert_eq!(last.end_x, PADDING + 14.0 * ADVANCE);
}

#[test]
fn the_last_line_is_cut_before_the_room_and_ends_in_an_ellipsis() {
    let room = 50.0;
    let mut host = clamped(
        &[FOUR_ROWS],
        250.0,
        Some(LineClamp::new(2).trailing_room(room)),
    );
    let last = host.measure(250.0).last_line.unwrap();
    assert_eq!(last.end_x, PADDING + 110.0 + ADVANCE);
    assert_eq!(
        last.end_x,
        250.0 - PADDING - room,
        "up to the room and no further"
    );
    let drawn = host.draw();
    let ellipsis: Vec<&Drawn> = drawn
        .iter()
        .filter(|d| matches!(d, Drawn::Label { text, .. } if text == ELLIPSIS))
        .collect();
    assert_eq!(ellipsis.len(), 1, "one ellipsis: {drawn:?}");
    let rect = ellipsis[0].rect().unwrap();
    assert_eq!((rect.x, rect.y), (110.0, ROW));

    let mut host = clamped(
        &[FOUR_ROWS],
        250.0,
        Some(LineClamp::new(2).trailing_room(60.0)),
    );
    let last = host.measure(250.0).last_line.unwrap();
    assert_eq!(last.end_x, PADDING + 90.0 + ADVANCE, "\"dddd eeee…\"");
}

#[test]
fn at_rest_the_cut_line_is_clipped_at_the_cut_and_nothing_past_it_is_drawn() {
    let mut host = clamped(
        &[FOUR_ROWS],
        250.0,
        Some(LineClamp::new(2).trailing_room(60.0)),
    );
    let steps = host.prepare().steps;
    let clips: Vec<Rect> = clips(&steps);
    assert_eq!(clips.len(), 2, "{clips:?}");
    assert_eq!(clips[0].bottom(), ROW, "the first row, whole");
    assert_eq!((clips[1].y, clips[1].height), (ROW, ROW));
    assert_eq!(
        clips[1].right(),
        90.0,
        "the second row, to the cut after \"dddd eeee\""
    );
    assert!(
        !steps.iter().any(|s| matches!(s, Step::Fade { .. })),
        "nothing faded at rest: {steps:?}"
    );
    let drawn = host.draw();
    let clipped_text = drawn
        .windows(2)
        .filter(|w| matches!((&w[0], &w[1]), (Drawn::Clip { .. }, Drawn::Text { .. })))
        .count();
    assert_eq!(clipped_text, 2);
}

#[test]
fn lines_are_counted_down_the_blocks_and_a_short_last_line_takes_the_ellipsis_after_its_text() {
    let mut host = clamped(
        &["one", "two", "three"],
        500.0,
        Some(LineClamp::new(2).trailing_room(60.0)),
    );
    let fitted = host.measure(500.0);
    assert!(fitted.truncated);
    assert_eq!(fitted.height, PADDING + 2.0 * ROW + GAP + PADDING);
    let last = fitted.last_line.unwrap();
    assert_eq!(last.top, PADDING + ROW + GAP);
    assert_eq!(last.end_x, PADDING + 3.0 * ADVANCE + ADVANCE);
    let drawn = host.draw();
    assert!(
        !drawn
            .iter()
            .any(|d| matches!(d, Drawn::Text { block, .. } if *block >= 3)),
        "{drawn:?}"
    );
}

#[test]
fn easing_it_open_draws_the_whole_content_with_the_changed_parts_faded() {
    let transition = ClampTransition {
        ellipsis: 0.25,
        tail: 0.5,
        after: 0.75,
    };
    let clamp = LineClamp::new(2).trailing_room(60.0).transition(transition);
    let mut host = clamped(&[FOUR_ROWS], 250.0, Some(clamp));
    let fitted = host.measure(250.0);
    assert!(fitted.truncated);
    assert_eq!(
        fitted.height,
        PADDING + 4.0 * ROW + PADDING,
        "as tall as the whole content"
    );
    let drawn = host.draw();
    let opacities: Vec<f32> = drawn
        .iter()
        .filter_map(|d| match d {
            Drawn::Clip { opacity, .. } => Some(*opacity),
            _ => None,
        })
        .collect();
    assert_eq!(opacities, [1.0, 1.0, 0.5, 0.75]);
    let ellipsis = drawn
        .iter()
        .find_map(|d| match d {
            Drawn::Label { text, color, .. } if text == ELLIPSIS => Some(color.a),
            _ => None,
        })
        .unwrap();
    assert!((ellipsis - 0.25).abs() < 1e-6, "{ellipsis}");
    let open = ClampTransition {
        ellipsis: 0.0,
        tail: 1.0,
        after: 1.0,
    };
    let mut host = clamped(
        &[FOUR_ROWS],
        250.0,
        Some(LineClamp::new(2).trailing_room(60.0).transition(open)),
    );
    let drawn = host.draw();
    assert!(!drawn.iter().any(|d| matches!(d, Drawn::Label { .. })));
}

#[test]
fn lifting_the_clamp_moves_nothing_drawn_before_the_cut() {
    let mut host = clamped(
        &[FOUR_ROWS],
        250.0,
        Some(LineClamp::new(2).trailing_room(60.0)),
    );
    let mut whole = clamped(&[FOUR_ROWS], 250.0, None);
    let text = |drawn: Vec<Drawn>| -> Vec<(usize, (f32, f32))> {
        drawn
            .into_iter()
            .filter_map(|d| match d {
                Drawn::Text { block, origin, .. } => Some((block, origin)),
                _ => None,
            })
            .collect()
    };
    let clamped_text = text(host.draw());
    let whole_text = text(whole.draw());
    assert_eq!(whole_text.len(), 1);
    assert!(
        clamped_text.iter().all(|t| *t == whole_text[0]),
        "{clamped_text:?}"
    );
}

#[test]
fn a_zero_line_clamp_is_one_line() {
    assert_eq!(LineClamp::new(0).lines, 1);
    let mut host = clamped(&[FOUR_ROWS], 250.0, Some(LineClamp::new(0)));
    assert_eq!(host.measure(250.0).height, PADDING + ROW + PADDING);
}

fn clips(steps: &[Step]) -> Vec<Rect> {
    let mut out = Vec::new();
    for step in steps {
        match step {
            Step::Clip { rect, steps } => {
                out.push(*rect);
                out.extend(clips(steps));
            }
            Step::Fade { steps, .. } => out.extend(clips(steps)),
            _ => {}
        }
    }
    out
}
