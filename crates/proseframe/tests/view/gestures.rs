use crate::view::view_rig::docs::numbered;
use std::cell::RefCell;
use std::rc::Rc;

use proseframe::document::Feature;
use proseframe::engine::{Command, NodeRef};
use proseframe::extension::{
    Autoscroll, CursorIcon, Extension, Gesture, GestureEvent, Handled, Host, PointerEvent,
    PointerInput,
};
use proseframe::view::clock::ManualClock;
use proseframe::view::fit::{FitContent, Sizing};
use proseframe::view::presentation::{NodeLook, Presentation};
use proseframe::view::test_host::TestHost;

type Heard = Rc<RefCell<Vec<String>>>;

struct Grip {
    heard: Heard,
    gesture: Gesture,
}

impl Grip {
    fn installed(host: &mut TestHost, gesture: Gesture) -> Heard {
        let heard = Heard::default();
        let told = heard.clone();
        host.add_feature(Feature::new("grip").extension(move || Grip {
            heard: told.clone(),
            gesture,
        }))
        .unwrap();
        heard
    }
}

fn describe(event: &PointerEvent) -> String {
    format!(
        "({:.0}, {:.0}){}",
        event.point.0,
        event.point.1,
        if event.inside { " inside" } else { "" }
    )
}

impl Extension for Grip {
    fn mouse_down(&mut self, event: &PointerEvent, host: &mut Host<'_>) -> Handled {
        if event.point.0 < 0.0 {
            host.begin_gesture(self.gesture);
            return Handled::Consumed;
        }
        Handled::Pass
    }

    fn mouse_move(&mut self, event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        self.heard
            .borrow_mut()
            .push(format!("hover {}", describe(event)));
        Handled::Pass
    }

    fn gesture(&mut self, event: GestureEvent, _host: &mut Host<'_>) {
        let line = match event {
            GestureEvent::Move(e) => format!("move {}", describe(&e)),
            GestureEvent::End(e) => format!("end {}", describe(&e)),
            GestureEvent::Cancel => "cancel".to_owned(),
        };
        self.heard.borrow_mut().push(line);
    }
}

struct Bystander(Heard);

impl Extension for Bystander {
    fn mouse_move(&mut self, _event: &PointerEvent, _host: &mut Host<'_>) -> Handled {
        self.0.borrow_mut().push("bystander".to_owned());
        Handled::Pass
    }
}

fn host() -> TestHost {
    timed_host().0
}

fn timed_host() -> (TestHost, ManualClock) {
    let mut host = TestHost::new(numbered(40));
    let clock = ManualClock::new(0);
    host.set_clock(clock.clone());
    frame(&mut host);
    (host, clock)
}

fn frame(host: &mut TestHost) {
    host.prepare();
    let scroll = host.frame_state().scroll_y();
    host.controller_mut()
        .set_origin(Some((40.0, 40.0 - scroll)));
}

fn press(host: &mut TestHost, at: (f32, f32)) {
    host.pointer(PointerInput::down(at));
}

fn drag(host: &mut TestHost, at: (f32, f32), inside: bool) {
    let mut input = PointerInput::moved(at, true);
    input.inside = inside;
    host.pointer(input);
}

fn release(host: &mut TestHost, at: (f32, f32)) {
    let mut input = PointerInput::up(at);
    input.inside = (0.0..500.0).contains(&at.0) && (0.0..600.0).contains(&at.1);
    host.pointer(input);
}

#[test]
fn a_gestures_moves_reach_its_owner_wherever_they_are_and_the_view_stands_aside() {
    let mut host = host();
    let heard = Grip::installed(
        &mut host,
        Gesture::new(Autoscroll::Off, Some(CursorIcon::Grabbing)),
    );
    let bystander = Heard::default();
    let told = bystander.clone();
    host.add_feature(Feature::new("bystander").extension(move || Bystander(told.clone())))
        .unwrap();
    let selection = host.selection();
    press(&mut host, (30.0, 45.0));
    assert!(host.gesture().is_some(), "the press began a gesture");
    assert!(host.is_focused());
    assert_eq!(host.cursor(), CursorIcon::Grabbing);
    drag(&mut host, (200.0, 100.0), true);
    drag(&mut host, (900.0, -300.0), false);
    assert_eq!(
        heard.borrow().as_slice(),
        ["move (160, 60) inside", "move (860, -340)"]
    );
    assert!(bystander.borrow().is_empty(), "only the owner hears them");
    assert_eq!(
        host.selection(),
        selection,
        "no drag selection, no caret moved"
    );
    assert!(!host.edit_state().is_drag_selecting());
    press(&mut host, (200.0, 200.0));
    assert_eq!(host.selection(), selection);
    release(&mut host, (900.0, 900.0));
    assert_eq!(heard.borrow().last().unwrap(), "end (860, 860)");
    assert!(host.gesture().is_none());
    assert_ne!(host.cursor(), CursorIcon::Grabbing);
    drag(&mut host, (200.0, 100.0), true);
    assert_eq!(bystander.borrow().len(), 1);
}

#[test]
fn escape_reaches_the_owner_as_a_cancel_before_the_keymap() {
    let mut host = host();
    let heard = Grip::installed(&mut host, Gesture::default());
    press(&mut host, (30.0, 45.0));
    let delivered = host.key("escape");
    assert!(delivered.response.consumed);
    assert_eq!(heard.borrow().as_slice(), ["cancel"]);
    assert!(host.gesture().is_none(), "Escape ends it");
    release(&mut host, (100.0, 45.0));
    assert_eq!(heard.borrow().len(), 1);
}

#[test]
fn the_owner_may_end_its_gesture_and_a_host_may_cancel_it() {
    struct Ender(Heard);
    impl Extension for Ender {
        fn mouse_down(&mut self, _event: &PointerEvent, host: &mut Host<'_>) -> Handled {
            host.begin_gesture(Gesture::default());
            Handled::Consumed
        }
        fn gesture(&mut self, event: GestureEvent, host: &mut Host<'_>) {
            self.0
                .borrow_mut()
                .push(format!("{event:?}").split('(').next().unwrap().to_owned());
            host.end_gesture();
        }
    }
    let mut host = host();
    let heard = Heard::default();
    let told = heard.clone();
    host.add_feature(Feature::new("ender").extension(move || Ender(told.clone())))
        .unwrap();
    press(&mut host, (100.0, 45.0));
    assert!(host.gesture().is_some());
    drag(&mut host, (110.0, 60.0), true);
    assert!(host.gesture().is_none(), "ended by its owner");
    drag(&mut host, (120.0, 70.0), true);
    assert_eq!(heard.borrow().as_slice(), ["Move"]);
}

#[test]
fn a_hosted_element_begins_a_gesture_for_an_installed_extension() {
    let mut host = host();
    let heard = Grip::installed(&mut host, Gesture::default());
    struct NotInstalled;
    impl Extension for NotInstalled {}
    assert!(!host.begin_gesture::<NotInstalled>(Gesture::default()));
    assert!(host.gesture().is_none());
    assert!(host.begin_gesture::<Grip>(Gesture::default()));
    drag(&mut host, (60.0, 300.0), true);
    release(&mut host, (60.0, 300.0));
    assert_eq!(
        heard.borrow().as_slice(),
        ["move (20, 260) inside", "end (20, 260) inside"]
    );
}

#[test]
fn the_gesture_outlives_its_node_collapsing_under_it() {
    let mut host = host();
    let heard = Grip::installed(&mut host, Gesture::default());
    assert!(host.begin_gesture::<Grip>(Gesture::default()));
    let pos = host.editor.document().block(0).unwrap().range.start;
    host.set_presentation(
        Presentation::new().with_node(NodeRef::block(pos), NodeLook::collapsed()),
    );
    frame(&mut host);
    drag(&mut host, (60.0, 50.0), true);
    release(&mut host, (60.0, 50.0));
    assert_eq!(heard.borrow().len(), 2);
    assert!(heard.borrow()[1].starts_with("end"));
}

#[test]
fn near_the_edge_the_page_autoscrolls_and_each_step_moves_the_pointer_over_it() {
    let (mut host, clock) = timed_host();
    let heard = Grip::installed(&mut host, Gesture::new(Autoscroll::NearEdge(48.0), None));
    host.size = (500.0, 300.0);
    frame(&mut host);
    press(&mut host, (30.0, 45.0));
    drag(&mut host, (100.0, 200.0), true);
    assert!(host.autoscroll().is_none());
    drag(&mut host, (100.0, 280.0), true);
    heard.borrow_mut().clear();
    let mut scrolls = Vec::new();
    for _ in 0..3 {
        clock.advance(8);
        let before = host.frame_state().scroll_y();
        let step = host.autoscroll().expect("a step");
        assert!(step.redraw);
        frame(&mut host);
        scrolls.push(host.frame_state().scroll_y() - before);
    }
    assert!(scrolls.iter().all(|dy| *dy > 0.0), "{scrolls:?}");
    let heard = heard.borrow();
    assert_eq!(heard.len(), 3, "{heard:?}");
    let ys: Vec<f32> = heard
        .iter()
        .map(|line| {
            let y = line.split(", ").nth(1).unwrap().split(')').next().unwrap();
            y.parse().unwrap()
        })
        .collect();
    assert!(ys.windows(2).all(|w| w[1] > w[0]), "{ys:?}");
}

#[test]
fn outside_the_viewport_mode_scrolls_only_past_the_edge() {
    let mut host = host();
    Grip::installed(&mut host, Gesture::new(Autoscroll::OutsideViewport, None));
    host.size = (500.0, 300.0);
    frame(&mut host);
    press(&mut host, (30.0, 45.0));
    drag(&mut host, (100.0, 290.0), true);
    assert!(host.autoscroll().is_none(), "inside: nothing");
    drag(&mut host, (100.0, 340.0), false);
    assert!(host.autoscroll().is_some(), "below the view: a step");
}

#[test]
fn a_view_fitted_to_its_content_asks_its_host_to_scroll() {
    let mut host = host();
    Grip::installed(&mut host, Gesture::new(Autoscroll::NearEdge(48.0), None));
    host.set_sizing(Sizing::FitContent(FitContent::default()));
    frame(&mut host);
    host.controller_mut().set_visible(Some((0.0, 300.0)));
    press(&mut host, (30.0, 45.0));
    drag(&mut host, (100.0, 290.0), true);
    let before = host.frame_state().scroll_y();
    assert!(host.autoscroll().is_some());
    assert_eq!(
        host.frame_state().scroll_y(),
        before,
        "its own scroll stays"
    );
    let asked = host
        .controller_mut()
        .take_autoscroll_request()
        .expect("a request");
    assert!(asked > 0.0, "down: {asked}");
}

#[test]
fn a_fitted_view_at_its_maximum_scrolls_inside_then_asks_its_host() {
    let (mut host, clock) = timed_host();
    Grip::installed(&mut host, Gesture::new(Autoscroll::NearEdge(48.0), None));
    host.set_sizing(Sizing::FitContent(FitContent::new().max_height(240.0)));
    frame(&mut host);
    assert!(host.prepare().fitted.is_some_and(|f| f.scrolls()));
    frame(&mut host);
    press(&mut host, (30.0, 45.0));
    drag(&mut host, (100.0, 270.0), true);
    let before = host.frame_state().scroll_y();
    assert!(host.autoscroll().is_some());
    assert!(host.frame_state().scroll_y() > before, "it scrolls inside");
    assert_eq!(host.controller_mut().take_autoscroll_request(), None);
    let mut asked = None;
    for _ in 0..1000 {
        clock.advance(8);
        host.autoscroll();
        asked = host.controller_mut().take_autoscroll_request();
        if asked.is_some() {
            break;
        }
    }
    assert!(asked.is_some_and(|dy| dy > 0.0), "{asked:?}");
}

#[test]
fn a_wheel_scrolls_and_the_gesture_goes_on_with_a_move_at_the_pointer() {
    let mut host = host();
    let heard = Grip::installed(&mut host, Gesture::default());
    press(&mut host, (30.0, 45.0));
    drag(&mut host, (100.0, 200.0), true);
    heard.borrow_mut().clear();
    assert!(host.wheel(100.0));
    assert!(host.gesture().is_some(), "still running");
    assert_eq!(heard.borrow().as_slice(), ["move (60, 260) inside"]);
}

#[test]
fn a_gesture_begun_in_a_press_takes_no_caret_and_starts_no_selection() {
    let mut host = host();
    Grip::installed(&mut host, Gesture::default());
    let pos = host.editor.document().block(3).unwrap().range.start + 2;
    host.editor
        .execute(Command::MoveTo { pos, extend: false })
        .unwrap();
    let before = host.selection();
    press(&mut host, (30.0, 45.0));
    assert_eq!(host.selection(), before);
    drag(&mut host, (200.0, 300.0), true);
    release(&mut host, (200.0, 300.0));
    assert_eq!(host.selection(), before);
}
