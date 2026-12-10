use std::time::Duration;

use crate::view::typography::CaretStyle;

/// When the caret was last made solid, and how long each phase lasts.
#[derive(Clone, Copy, Debug)]
pub struct Blink {
    last_activity_ms: u64,
    interval: Duration,
}

impl Default for Blink {
    fn default() -> Blink {
        Blink::new()
    }
}

impl Blink {
    /// A blink at the default caret style's interval, made solid at time
    /// zero: note the activity that makes it solid
    /// ([`Blink::note_activity`]).
    pub fn new() -> Blink {
        Blink::with_interval(CaretStyle::default().blink_interval)
    }

    /// A blink of `interval` on and `interval` off, made solid at time
    /// zero.
    pub fn with_interval(interval: Duration) -> Blink {
        Blink {
            last_activity_ms: 0,
            interval,
        }
    }

    /// How long the caret stays on, and off, while blinking.
    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// Change the interval (the typography's caret style changed). The
    /// phase is measured from the last activity at the new interval; zero
    /// stops the blinking.
    pub fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
    }

    /// Restart the cycle at `now_ms`: the caret is solid for one whole
    /// interval after every edit or movement.
    pub fn note_activity(&mut self, now_ms: u64) {
        self.last_activity_ms = now_ms;
    }

    /// Whether the caret is in an "on" phase at `now_ms`. A time before
    /// the last activity (a clock that was replaced) counts as the
    /// activity's own instant.
    pub fn on(&self, now_ms: u64) -> bool {
        self.phase(self.elapsed(now_ms))
    }

    fn elapsed(&self, now_ms: u64) -> Duration {
        Duration::from_millis(now_ms.saturating_sub(self.last_activity_ms))
    }

    /// [`Blink::on`] at a given time since the last activity, for a
    /// caller that measures that itself.
    pub fn phase(&self, elapsed: Duration) -> bool {
        let interval = self.interval.as_millis();
        if elapsed < self.interval || interval == 0 {
            return true;
        }
        (elapsed.as_millis() / interval).is_multiple_of(2)
    }

    /// How long from `now_ms` until the next toggle, for an adapter
    /// scheduling the frame that draws it, with a millisecond of slack, so
    /// the frame lands after the boundary rather than on it. `None` for a caret that does
    /// not blink (a zero interval), which needs no frame at all; never
    /// longer than [`Blink::LONGEST_WAIT`], so an interval too long to
    /// mean anything (`Duration::MAX`) still makes a timer a platform can
    /// set.
    pub fn next_toggle(&self, now_ms: u64) -> Option<Duration> {
        if self.interval.is_zero() {
            return None;
        }
        let elapsed = self.elapsed(now_ms);
        let interval = self.interval.as_millis();
        let phase = Duration::from_millis((elapsed.as_millis() % interval) as u64);
        let wait = self
            .interval
            .saturating_sub(phase)
            .saturating_add(Duration::from_millis(1));
        Some(wait.min(Blink::LONGEST_WAIT))
    }

    /// The longest [`Blink::next_toggle`] answers: the caret is drawn
    /// again at least this often while it blinks.
    pub const LONGEST_WAIT: Duration = Duration::from_secs(60 * 60);
}
