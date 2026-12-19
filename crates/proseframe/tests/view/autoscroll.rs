use std::cell::Cell;
use std::rc::Rc;

use proseframe::adapter::front_end::editing::{autoscroll_velocity, edge_velocity};
use proseframe::document::Feature;
use proseframe::extension::{
    Autoscroll, Extension, Gesture, Handled, Host, PointerEvent, PointerInput,
};
use proseframe::view::autoscroll::AutoscrollStep;
use proseframe::view::clock::ManualClock;
use proseframe::view::fit::{FitContent, Sizing};
use proseframe::view::test_host::TestHost;

use crate::view::view_rig::docs::numbered;

const BELOW: (f32, f32) = (100.0, 304.0);
const SPEED: f32 = 3840.0;

struct Page {
    host: TestHost,
    clock: ManualClock,
}

impl Page {
    fn new(blocks: usize) -> Page {
        let mut host = TestHost::new(numbered(blocks));
        let clock = ManualClock::new(0);
        host.set_clock(clock.clone());
        host.set_reduced_motion(false);
        host.size = (500.0, 300.0);
        let mut page = Page { host, clock };
        page.place();
        page
    }

    fn place(&mut self) {
        self.host.prepare();
        let scroll = self.scroll();
        self.host
            .controller_mut()
            .set_origin(Some((40.0, 40.0 - scroll)));
    }

    fn scroll(&self) -> f32 {
        self.host.frame_state().scroll_y()
    }

    fn held(blocks: usize) -> Page {
        let mut page = Page::new(blocks);
        page.press();
        page.drag(BELOW);
        page
    }

    fn press(&mut self) {
        self.host.pointer(PointerInput::down((60.0, 50.0)));
    }

    fn drag(&mut self, at: (f32, f32)) {
        self.host.pointer(PointerInput::moved(at, true));
    }

    fn frame(&mut self, ms: u64) -> f32 {
        self.clock.advance(ms);
        let before = self.scroll();
        self.host.autoscroll();
        self.place();
        self.scroll() - before
    }

    fn frames(&mut self, count: usize) -> Vec<f32> {
        (0..count).map(|_| self.frame(8)).collect()
    }

    fn at_rest(&mut self) -> bool {
        self.host.autoscroll().is_none()
    }
}

fn halving(step: AutoscrollStep) -> f32 {
    let left = 0.5_f32.powf(step.elapsed.as_secs_f32() / 0.040);
    step.heading + (step.page - step.heading) * left
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

#[test]
fn the_speed_is_the_distance_past_the_edge_or_the_depth_into_the_zone() {
    for (y, scale, speed) in [
        (50.0, 1.0, 0.0),
        (100.0, 1.0, 0.0),
        (104.0, 1.0, 3840.0),
        (-60.0, 1.0, -10560.0),
        (104.0, 0.5, 1920.0),
    ] {
        assert_eq!(autoscroll_velocity(y, 0.0, 100.0, scale), speed, "{y}");
    }
    for (y, scale, speed) in [
        (50.0, 1.0, 0.0),
        (82.0, 1.0, 720.0),
        (90.0, 1.0, 2880.0),
        (0.0, 1.0, -5760.0),
        (500.0, 1.0, 11520.0),
        (90.0, 2.0, 5760.0),
    ] {
        assert_eq!(edge_velocity(y, 0.0, 100.0, 20.0, scale), speed, "{y}");
    }
}

#[test]
fn the_first_frame_counts_as_one_of_120_and_a_hitch_as_50_ms() {
    let mut page = Page::held(400);
    let went = [0, 10, 900].map(|ms| page.frame(ms));
    let expected = [SPEED / 120.0, SPEED * 0.010, SPEED * 0.050];
    assert!(
        went.iter().zip(expected).all(|(a, b)| near(*a, b)),
        "{went:?}"
    );
}

#[test]
fn a_gesture_near_the_edge_scrolls_as_far_in_the_same_time_at_any_frame_rate() {
    struct Grip;
    impl Extension for Grip {
        fn mouse_down(&mut self, _event: &PointerEvent, host: &mut Host<'_>) -> Handled {
            host.begin_gesture(Gesture::new(Autoscroll::NearEdge(48.0), None));
            Handled::Consumed
        }
    }
    for frame_ms in [4, 8, 16, 32] {
        let mut page = Page::new(400);
        page.host
            .add_feature(Feature::new("grip").extension(|| Grip))
            .unwrap();
        page.press();
        page.drag((100.0, 276.0));
        page.frame(0);
        let went: f32 = (0..320 / frame_ms).map(|_| page.frame(frame_ms)).sum();
        assert!((went - 2880.0 * 0.320).abs() < 1.0, "{frame_ms}: {went}");
    }
}

#[test]
fn with_no_easing_the_page_stops_when_the_pointer_comes_back_inside() {
    let mut page = Page::held(400);
    assert!(page.frames(3).iter().all(|dy| *dy > 0.0));
    page.drag((100.0, 150.0));
    assert_eq!(page.frames(2), [0.0, 0.0]);
    assert!(page.at_rest());
}

#[test]
fn an_eased_page_settles_at_full_speed_and_arrives_after_the_pointer_comes_back() {
    let mut page = Page::held(400);
    page.host.set_autoscroll_easing(|| halving);
    let steps = page.frames(60);
    let full = SPEED * 0.008;
    assert!(steps[0] < full * 0.2, "{steps:?}");
    assert!(steps.windows(2).all(|pair| pair[1] > pair[0] - 0.05));
    assert!((steps[59] - full).abs() < 0.5, "{steps:?}");

    page.drag((100.0, 150.0));
    let mut slower = Vec::new();
    while !page.at_rest() {
        slower.push(page.frame(8));
        assert!(slower.len() < 200, "it arrives: {slower:?}");
    }
    assert!(slower.len() > 10, "{slower:?}");
    assert!(
        slower.iter().all(|dy| *dy > 0.0 && *dy < full),
        "{slower:?}"
    );
}

#[test]
fn each_drag_is_eased_afresh_and_ends_at_once() {
    struct Alive(Rc<Cell<i32>>);
    impl Drop for Alive {
        fn drop(&mut self) {
            self.0.set(self.0.get() - 1);
        }
    }
    let (made, alive) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let mut page = Page::new(400);
    let (make, live) = (made.clone(), alive.clone());
    page.host.set_autoscroll_easing(move || {
        make.set(make.get() + 1);
        live.set(live.get() + 1);
        let held = Alive(live.clone());
        move |step| {
            let _ = &held;
            halving(step)
        }
    });
    let ends: [fn(&mut Page); 2] = [
        |page| {
            page.host.pointer(PointerInput::up(BELOW));
        },
        |page| {
            assert!(page.host.key("escape").response.consumed);
        },
    ];
    for (i, end) in ends.into_iter().enumerate() {
        page.press();
        page.drag(BELOW);
        page.frames(10);
        assert_eq!((made.get(), alive.get()), (i as i32 + 1, 1));
        end(&mut page);
        assert_eq!(alive.get(), 0, "what it remembered is gone");
        assert!(page.at_rest());
        assert_eq!(page.frames(3), [0.0; 3], "no drift");
        page.drag((100.0, 310.0));
        assert!(page.at_rest(), "the drag is over");
        page.host.pointer(PointerInput::up(BELOW));
    }
}

#[test]
fn what_the_easing_answers_stays_in_the_document_and_reduced_motion_skips_it() {
    for (answer, reduced, expected) in [
        (f32::MAX, false, None),
        (-1e9, false, Some(0.0)),
        (f32::NAN, false, Some(SPEED / 120.0)),
        (-1e9, true, Some(SPEED / 120.0)),
    ] {
        let mut page = Page::held(40);
        page.host.set_reduced_motion(reduced);
        page.host.set_autoscroll_easing(move || move |_| answer);
        page.frame(8);
        let expected = expected.unwrap_or(page.host.frame_state().max_scroll());
        assert!(near(page.scroll(), expected), "{answer}: {}", page.scroll());
    }
}

#[test]
fn inside_the_page_only_a_real_move_reveals_a_line() {
    let mut page = Page::new(400);
    page.press();
    page.drag((100.0, 295.0));
    let revealed = page.frame(8);
    assert!(revealed > 0.0, "the line the pointer reached");
    assert_eq!(page.frames(5), [0.0; 5], "not line after line");
}

#[test]
fn a_fitted_view_asks_its_host_for_eased_steps_until_its_end_shows() {
    let mut page = Page::new(40);
    page.host.set_autoscroll_easing(|| halving);
    page.host
        .set_sizing(Sizing::FitContent(FitContent::default()));
    page.place();
    page.host.controller_mut().set_visible(Some((0.0, 300.0)));
    let hidden = page.host.fitted_height().unwrap() - 300.0;
    page.press();
    page.drag(BELOW);
    let (mut asked, mut first) = (0.0, None);
    for _ in 0..200 {
        page.clock.advance(8);
        page.host.autoscroll();
        let control = page.host.controller_mut();
        let Some(dy) = control.take_autoscroll_request() else {
            break;
        };
        first.get_or_insert(dy);
        asked += dy;
        control.set_origin(Some((40.0, 40.0 - asked)));
    }
    assert!(first.is_some_and(|dy| dy < SPEED * 0.004), "{first:?}");
    assert!((asked - hidden).abs() < 0.1, "{asked} of {hidden}");
}
