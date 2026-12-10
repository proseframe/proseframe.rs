#![cfg(feature = "gpui")]

use std::time::Duration;

use gpui::{Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use proseframe::adapter::front_end::ViewFrontEnd;
use proseframe::engine::SurfaceConfig;
use proseframe::gpui::{CaretBlink, EditorView};
use proseframe::model::Document;
use proseframe::view::clock::{Clock, ManualClock};
use proseframe::view::typography::Typography;

const INTERVAL_MS: u64 = 530;

fn open(cx: &mut TestAppContext, clock: &ManualClock) -> (Entity<EditorView>, VisualTestContext) {
    let mut typography = Typography::with_family("Mono", None);
    typography.caret.blink_interval = Duration::from_millis(INTERVAL_MS);
    let view_clock = clock.clone();
    let doc = crate::mounted::handle(Document::in_memory(), SurfaceConfig::rich_text(), clock);
    let window = cx.open_window(size(px(400.0), px(200.0)), move |_, cx| {
        let mut view = crate::mounted::view(&doc, typography, cx);
        view.style_mut().set_clock(view_clock);
        view
    });
    let view = window.root(cx).expect("the window's view");
    let mut vcx = VisualTestContext::from_window(*window, cx);
    vcx.update(|window, cx| {
        window.activate_window();
        view.read(cx).focus_handle(cx).focus(window, cx);
    });
    vcx.run_until_parked();
    (view, vcx)
}

fn frame_after(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    clock: &ManualClock,
    ms: u64,
) {
    clock.advance(ms);
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

fn drawn(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        view.read(cx)
            .front_end()
            .caret_visible(window.is_window_active())
    })
}

#[gpui::test]
fn without_the_setting_a_shown_caret_blinks_at_the_typographys_interval(cx: &mut TestAppContext) {
    let clock = ManualClock::new(10_000);
    let (view, mut cx) = open(cx, &clock);
    view.update(&mut cx, |view, _| view.reveal_caret());
    frame_after(&view, &mut cx, &clock, 0);
    assert!(!view.read_with(&cx, |view, _| view.front_end().caret_steady()));
    assert!(drawn(&view, &mut cx), "solid for the first interval");
    frame_after(&view, &mut cx, &clock, INTERVAL_MS);
    assert!(!drawn(&view, &mut cx), "off for the second");
    assert!(view.read_with(&cx, |view, _| view.front_end().next_blink(true).is_some()));
}

#[gpui::test]
fn a_steady_setting_holds_the_caret_on_whenever_the_frame_lands(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(CaretBlink::Steady));
    let clock = ManualClock::new(10_000);
    let (view, mut cx) = open(cx, &clock);
    assert_eq!(cx.update(|_, cx| CaretBlink::of(cx)), CaretBlink::Steady);
    for _ in 0..12 {
        frame_after(&view, &mut cx, &clock, INTERVAL_MS / 2 + 1);
        assert!(view.read_with(&cx, |view, _| view.front_end().caret_steady()));
        assert!(
            drawn(&view, &mut cx),
            "on at {} ms",
            clock.now_ms() - 10_000
        );
        assert_eq!(
            view.read_with(&cx, |view, _| view.front_end().next_blink(true)),
            None
        );
    }

    cx.update(|_, cx| cx.set_global(CaretBlink::Blinks));
    frame_after(&view, &mut cx, &clock, 0);
    assert!(!view.read_with(&cx, |view, _| view.front_end().caret_steady()));
    assert!(view.read_with(&cx, |view, _| view.front_end().next_blink(true).is_some()));
}
