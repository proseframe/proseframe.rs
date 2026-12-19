//! How fast a page scrolls by itself during a drag, and how a host eases
//! it.
//!
//! The speed depends on where the pointer is and is in pixels a second, so
//! a held drag covers the same distance in the same time at any frame rate.
//! [`Typography::autoscroll_speed`](crate::view::typography::Typography::autoscroll_speed)
//! scales it.
//!
//! The page goes straight to where that speed takes it, unless the host
//! eases it ([`FrontEnd::set_autoscroll_easing`](crate::adapter::front_end::FrontEnd::set_autoscroll_easing)):
//!
//! ```
//! # #[cfg(feature = "automerge")] {
//! # use proseframe::model::Document;
//! # use proseframe::view::test_host::TestHost;
//! use proseframe::view::autoscroll::AutoscrollStep;
//!
//! # let mut view = TestHost::new(Document::new());
//! // Cover half of what is left every 40 milliseconds.
//! view.set_autoscroll_easing(|| {
//!     |step: AutoscrollStep| {
//!         let left = 0.5_f32.powf(step.elapsed.as_secs_f32() / 0.040);
//!         step.heading + (step.page - step.heading) * left
//!     }
//! });
//! # }
//! ```

use std::time::{Duration, Instant};

const FIRST_FRAME: Duration = Duration::from_nanos(1_000_000_000 / 120);
const LONGEST_FRAME: Duration = Duration::from_millis(50);
const ARRIVED: f32 = 0.5;

const SPEED_PER_PIXEL_PAST: f32 = 120.0;
const REACH: f32 = 28.0;
const EDGE_SPEED: f32 = 2880.0;

/// One frame of a page scrolling by itself, as its easing sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct AutoscrollStep {
    /// Where the page is, in pixels scrolled. Read it each frame rather
    /// than remember it: a wheel or a layout change moves the page too.
    pub page: f32,
    /// Where the page is heading: where it would be now with no easing.
    pub heading: f32,
    /// The time since the last frame, at most 50 milliseconds.
    pub elapsed: Duration,
}

type Easing = Box<dyn FnMut(AutoscrollStep) -> f32>;

crate::model::pub_for_internals_item! {
    /// How fast a drag at `y` scrolls a page between `top` and `bottom`, in
    /// pixels a second: none inside it, faster the further past it.
    pub fn autoscroll_velocity(y: f32, top: f32, bottom: f32, scale: f32) -> f32 {
        let speed = |past: f32| (past + REACH) * SPEED_PER_PIXEL_PAST * scale;
        if y < top {
            -speed(top - y)
        } else if y > bottom {
            speed(y - bottom)
        } else {
            0.0
        }
    }
}

crate::model::pub_for_internals_item! {
    /// How fast a drag at `y` scrolls as it nears either edge, in pixels a
    /// second, rising over the `zone` inside the page.
    pub fn edge_velocity(y: f32, top: f32, bottom: f32, zone: f32, scale: f32) -> f32 {
        let zone = if zone.is_nan() { 0.0 } else { zone.max(0.0) };
        let ramp = if zone == 0.0 { 40.0 } else { zone / 2.0 };
        let speed = |depth: f32| EDGE_SPEED * scale * (depth / ramp).clamp(0.25, 4.0);
        if y < top + zone {
            -speed(top + zone - y)
        } else if y > bottom - zone {
            speed(y - (bottom - zone))
        } else {
            0.0
        }
    }
}

#[derive(Default)]
pub(crate) struct DragScroll {
    speed: f32,
    ahead: f32,
    asked: f32,
    last: Option<Instant>,
    easing: Option<Easing>,
    start_easing: Option<Box<dyn Fn() -> Easing>>,
}

impl std::fmt::Debug for DragScroll {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DragScroll")
            .field("speed", &self.speed)
            .field("ahead", &self.ahead)
            .field("last", &self.last)
            .field("eased", &self.start_easing.is_some())
            .finish_non_exhaustive()
    }
}

impl DragScroll {
    pub(crate) fn set_easing<E>(&mut self, start: impl Fn() -> E + 'static)
    where
        E: FnMut(AutoscrollStep) -> f32 + 'static,
    {
        self.start_easing = Some(Box::new(move || Box::new(start())));
        self.easing = None;
    }

    pub(crate) fn stop(&mut self) {
        *self = DragScroll {
            start_easing: self.start_easing.take(),
            ..DragScroll::default()
        };
    }

    pub(crate) fn set_speed(&mut self, speed: f32) {
        self.speed = speed;
    }

    pub(crate) fn speed(&self) -> f32 {
        self.speed
    }

    pub(crate) fn reveal(&mut self, by: f32) {
        let further = by * self.ahead >= 0.0 && by.abs() > self.ahead.abs();
        if further && by.abs() > 0.01 {
            self.ahead = by;
        }
    }

    pub(crate) fn is_moving(&self) -> bool {
        self.ahead != 0.0 || self.last.is_some()
    }

    pub(crate) fn wants_frames(&self, (up, down): (f32, f32)) -> bool {
        self.is_moving()
            || (self.speed > 0.0 && down > ARRIVED)
            || (self.speed < 0.0 && up < -ARRIVED)
    }

    pub(crate) fn step(
        &mut self,
        now: Instant,
        scroll: f32,
        (up, down): (f32, f32),
        reduced_motion: bool,
    ) -> f32 {
        let elapsed = self.last.replace(now).map_or(FIRST_FRAME, |last| {
            now.saturating_duration_since(last).min(LONGEST_FRAME)
        });
        let ahead = (self.ahead + self.speed * elapsed.as_secs_f32()).clamp(up, down);
        let held = match self.speed {
            speed if speed > 0.0 => ahead >= down,
            speed if speed < 0.0 => ahead <= up,
            _ => true,
        };
        let mut by = ahead;
        if !reduced_motion && let Some(start) = &self.start_easing {
            let page = scroll + self.asked;
            let eased = self.easing.get_or_insert_with(start)(AutoscrollStep {
                page,
                heading: page + ahead,
                elapsed,
            });
            if eased.is_finite() {
                by = (eased - page).clamp(up, down);
            }
        }
        self.ahead = ahead - by;
        if held && !elapsed.is_zero() && by.abs() < ARRIVED && self.ahead.abs() < ARRIVED {
            by = ahead;
            self.ahead = 0.0;
            self.last = None;
        }
        by
    }

    pub(crate) fn asked_host(&mut self, dy: f32) {
        self.asked += dy;
    }
}
