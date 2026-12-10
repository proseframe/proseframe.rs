use std::time::Duration;

use proseframe::adapter::front_end::FrontEnd;
use proseframe::adapter::front_end::blink::Blink;
use proseframe::engine::SurfaceConfig;
use proseframe::model::Document;
use proseframe::view::MonoShaper;
use proseframe::view::clock::{Clock, ManualClock};
use proseframe::view::typography::{CaretStyle, Typography};

const INTERVAL: Duration = Duration::from_millis(530);
const INTERVAL_MS: u64 = 530;
const T0: u64 = 10_000;

#[test]
fn the_caret_is_solid_for_one_whole_interval_after_any_activity() {
    let mut blink = Blink::with_interval(INTERVAL);
    blink.note_activity(T0);
    assert!(blink.on(T0), "solid the instant activity happened");
    assert!(blink.on(T0 + INTERVAL_MS - 1));
    assert!(!blink.on(T0 + INTERVAL_MS));
    assert!(blink.on(T0 + 2 * INTERVAL_MS));
    assert!(blink.phase(Duration::ZERO));
    assert!(blink.phase(INTERVAL - Duration::from_millis(1)));
    assert!(!blink.phase(INTERVAL));
    assert!(!blink.phase(INTERVAL * 2 - Duration::from_millis(1)));
    assert!(blink.phase(INTERVAL * 2));
    assert!(!blink.phase(INTERVAL * 3));
}

#[test]
fn the_next_toggle_is_the_rest_of_the_current_interval() {
    let mut blink = Blink::with_interval(INTERVAL);
    blink.note_activity(T0);
    let slack = Duration::from_millis(1);
    assert_eq!(blink.next_toggle(T0), Some(INTERVAL + slack));
    assert_eq!(
        blink.next_toggle(T0 + 400),
        Some(Duration::from_millis(INTERVAL_MS - 400) + slack)
    );
    assert_eq!(
        blink.next_toggle(T0 + INTERVAL_MS + 30),
        Some(Duration::from_millis(INTERVAL_MS - 30) + slack)
    );
}

#[test]
fn noting_activity_makes_it_solid_again() {
    let mut blink = Blink::with_interval(INTERVAL);
    blink.note_activity(T0);
    assert!(!blink.on(T0 + INTERVAL_MS));
    blink.note_activity(T0 + INTERVAL_MS);
    assert!(blink.on(T0 + INTERVAL_MS));
    assert!(blink.on(T0 + 2 * INTERVAL_MS - 1));
}

#[test]
fn a_time_before_the_activity_is_solid() {
    let mut blink = Blink::with_interval(INTERVAL);
    blink.note_activity(T0);
    assert!(blink.on(0));
    assert_eq!(
        blink.next_toggle(0),
        Some(INTERVAL + Duration::from_millis(1))
    );
}

#[test]
fn the_interval_is_the_caret_styles() {
    assert_eq!(
        Blink::new().interval(),
        CaretStyle::default().blink_interval
    );
    let mut blink = Blink::with_interval(INTERVAL);
    blink.set_interval(Duration::from_millis(100));
    assert!(blink.phase(Duration::from_millis(99)));
    assert!(!blink.phase(Duration::from_millis(100)));
    assert!(blink.phase(Duration::from_millis(200)));
}

#[test]
fn a_zero_interval_never_blinks_and_asks_for_no_frame() {
    let blink = Blink::with_interval(Duration::ZERO);
    assert!(blink.on(T0) && blink.on(T0 + 5_000) && blink.phase(Duration::from_secs(5)));
    assert_eq!(blink.next_toggle(T0), None);
}

#[test]
fn a_huge_interval_waits_a_bounded_time() {
    let mut blink = Blink::with_interval(Duration::MAX);
    blink.note_activity(T0);
    assert!(blink.on(T0 + 1));
    assert_eq!(blink.next_toggle(T0 + 1), Some(Blink::LONGEST_WAIT));
}

#[test]
fn the_caret_blinks_only_in_a_focused_view_that_takes_typing() {
    let mut typography = Typography::with_family("Mono", None);
    typography.caret.blink_interval = INTERVAL;
    let (mut editor, mut layout, mut core) = FrontEnd::open(
        Document::in_memory(),
        SurfaceConfig::rich_text(),
        typography,
    );
    let clock = ManualClock::new(T0);
    core.set_clock(clock.clone());
    core.bind(&mut editor, &mut layout)
        .prepare(&MonoShaper { advance: 10.0 }, (400.0, 300.0));
    assert_eq!(core.blink().interval(), INTERVAL);
    core.blink_mut().note_activity(T0);

    assert!(core.caret_blinks(true));
    assert!(core.caret_visible(true), "solid right after activity");
    assert_eq!(
        core.next_blink(true),
        Some(INTERVAL + Duration::from_millis(1))
    );
    clock.advance(INTERVAL_MS);
    assert!(!core.caret_visible(true), "off for the second interval");
    assert!(
        core.bind(&mut editor, &mut layout)
            .insert_from_input(None, "a")
    );
    assert!(core.caret_visible(true), "solid again after typing");
    clock.advance(INTERVAL_MS - 1);
    assert!(core.caret_visible(true));
    clock.advance(1);
    assert!(!core.caret_visible(true));

    assert!(!core.caret_visible(false));
    assert_eq!(core.next_blink(false), None);
    core.set_focused(false);
    assert!(!core.caret_visible(true));
    assert_eq!(core.next_blink(true), None);
    core.set_focused(true);
    editor
        .set_access(proseframe::engine::Access::ReadOnly)
        .unwrap();
    core.bind(&mut editor, &mut layout);
    assert!(!core.caret_visible(true));
    assert_eq!(core.next_blink(true), None);
    editor
        .set_access(proseframe::engine::Access::Writable)
        .unwrap();
    core.bind(&mut editor, &mut layout);

    core.blink_mut().set_interval(Duration::ZERO);
    assert!(core.caret_visible(true));
    assert_eq!(core.next_blink(true), None);
}

#[test]
fn a_kept_caret_is_drawn_steady_while_the_view_is_not_focused() {
    let mut typography = Typography::with_family("Mono", None);
    typography.caret.blink_interval = INTERVAL;
    let (mut editor, mut layout, mut core) = FrontEnd::open(
        Document::in_memory(),
        SurfaceConfig::rich_text(),
        typography,
    );
    let clock = ManualClock::new(T0);
    core.set_clock(clock.clone());
    core.bind(&mut editor, &mut layout)
        .prepare(&MonoShaper { advance: 10.0 }, (400.0, 300.0));
    core.blink_mut().note_activity(T0);
    assert!(!core.caret_kept(), "off by default");
    core.set_focused(false);
    assert!(!core.caret_visible(true));
    core.set_caret_kept(true);
    for _ in 0..3 {
        assert!(core.caret_visible(true), "steady through every phase");
        assert_eq!(core.next_blink(true), None, "no timer");
        clock.advance(INTERVAL_MS);
    }
    assert!(!core.caret_visible(false), "not in a background window");
    editor
        .set_access(proseframe::engine::Access::ReadOnly)
        .unwrap();
    core.bind(&mut editor, &mut layout);
    assert!(!core.caret_visible(true), "not where typing is refused");
    editor
        .set_access(proseframe::engine::Access::Writable)
        .unwrap();
    core.bind(&mut editor, &mut layout);
    core.set_focused(true);
    core.blink_mut().note_activity(clock.now_ms());
    assert!(core.caret_visible(true));
    clock.advance(INTERVAL_MS);
    assert!(!core.caret_visible(true), "it blinks again");
    assert!(core.next_blink(true).is_some());

    let mut doc = proseframe::model::testing::fresh();
    doc.insert(1, "Kept").unwrap();
    let mut host = proseframe::view::test_host::TestHost::new(
        proseframe::model::testing::without_history(&mut doc),
    );
    host.editor
        .set_selection(proseframe::engine::Selection::caret(3))
        .unwrap();
    let carets = |host: &mut proseframe::view::test_host::TestHost| {
        host.draw()
            .iter()
            .filter_map(proseframe::view::test_host::Drawn::rect)
            .filter(|r| r.width <= 3.0 && r.height >= 8.0)
            .count()
    };
    assert_eq!(carets(&mut host), 1, "focused");
    host.set_focused(false);
    assert_eq!(carets(&mut host), 0, "unfocused");
    host.set_caret_kept(true);
    assert_eq!(carets(&mut host), 1, "kept");
}

#[test]
fn a_steady_caret_is_drawn_at_every_time_and_asks_for_no_frame() {
    let mut typography = Typography::with_family("Mono", None);
    typography.caret.blink_interval = INTERVAL;
    let (mut editor, mut layout, mut core) = FrontEnd::open(
        Document::in_memory(),
        SurfaceConfig::rich_text(),
        typography,
    );
    let clock = ManualClock::new(T0);
    core.set_clock(clock.clone());
    core.blink_mut().note_activity(T0);
    assert!(!core.caret_steady(), "off by default");
    core.set_caret_steady(true);
    assert!(core.caret_steady());
    assert_eq!(
        core.next_blink(true),
        None,
        "steady at once, before a frame"
    );
    let shaper = MonoShaper { advance: 10.0 };
    for _ in 0..8 {
        core.bind(&mut editor, &mut layout)
            .prepare(&shaper, (400.0, 300.0));
        assert!(core.caret_visible(true), "on at {} ms", clock.now_ms() - T0);
        assert_eq!(core.next_blink(true), None);
        clock.advance(INTERVAL_MS / 2 + 1);
    }
    assert!(!core.caret_visible(false));

    core.set_caret_steady(false);
    core.bind(&mut editor, &mut layout)
        .prepare(&shaper, (400.0, 300.0));
    assert_eq!(core.blink().interval(), INTERVAL, "the typography's again");
    assert!(core.next_blink(true).is_some(), "blinking again");
}
