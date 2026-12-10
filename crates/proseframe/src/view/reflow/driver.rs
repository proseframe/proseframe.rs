use std::rc::Rc;
use std::time::Duration;

use crate::view::layout::DocumentLayout;
use crate::view::theme::Theme;

use super::moment::Moment;
use super::motion::{After, Reflow, Snapshot};
use super::timing::ReflowTuning;

fn kinds(layout: &DocumentLayout) -> (u64, u64, u64, u64) {
    (
        layout.hiding_changes(),
        layout.presentation_changes(),
        layout.document_changes(),
        layout.edit_changes(),
    )
}

/// What runs a motion's progress.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReflowClock {
    /// The front end's own clock ([`crate::adapter::front_end::FrontEnd::clock`]):
    /// the motion starts on the frame that takes the change in, runs for
    /// its length ([`ReflowTuning::length_ms`]) and ends by itself. The
    /// default.
    #[default]
    Builtin,
    /// The host's: a motion starts at progress 0 and is drawn wherever
    /// [`Driver::set_progress`] puts it, forward or back, until
    /// [`Driver::finish`] ends it (or input does, or the next change of
    /// what is hidden takes it over). For scrubbing, or an animation
    /// system of the host's own; the host asks for its frames.
    Host,
}

#[derive(Clone, Debug)]
struct Pending {
    snapshot: Snapshot,
    scroll: f32,
    started_ms: u64,
    height: Option<f32>,
    interrupted: Option<Moment>,
    presented: bool,
}

#[derive(Clone, Debug)]
struct Running {
    reflow: Rc<Reflow>,
    started_ms: u64,
    key: (u64, u64, u64),
    presented: bool,
}

fn layout_key(layout: &DocumentLayout) -> (u64, u64, u64) {
    (
        layout.invalidations(),
        layout.reflow_changes(),
        layout.document_changes(),
    )
}

/// What a front end keeps to animate hiding and showing: whether the
/// motion is on, its numbers, its clock, the change waiting to be
/// animated, the motion running and the last one (for a replay).
///
/// Every front end over [`crate::adapter::front_end::FrontEnd`] has one
/// ([`crate::adapter::front_end::FrontEnd::reflow`]); turning it on is the
/// front end's `set_reflow(true)` (GPUI's and egui's views, the headless
/// test host) or [`crate::adapter::front_end::Bound::set_reflow`]. The rest
/// is here: the numbers, the clock, where the motion is now.
#[derive(Clone, Debug, Default)]
pub struct Driver {
    tuning: ReflowTuning,
    clock: ReflowClock,
    enabled: bool,
    seen: u64,
    seen_kinds: (u64, u64, u64, u64),
    rescroll: bool,
    pending: Option<Pending>,
    running: Option<Running>,
    last: Option<Running>,
    host_progress: f32,
    moment: Option<Moment>,
    drawn: bool,
}

impl Driver {
    /// Turn the motion on or off, for the view over `layout`. Off (the
    /// default), hiding and showing snap and the layout records nothing.
    pub fn set_enabled(&mut self, on: bool, layout: &mut DocumentLayout) {
        self.enabled = on;
        layout.set_reflow_snapshots(on);
        self.seen = layout.reflow_changes();
        self.seen_kinds = kinds(layout);
        if !on {
            self.pending = None;
            self.running = None;
            self.last = None;
            self.moment = None;
        }
    }

    /// Whether the motion is on.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Every number of the motion.
    pub fn tuning(&self) -> &ReflowTuning {
        &self.tuning
    }

    /// Every number of the motion, to change: read at every frame, so a
    /// change reaches a motion under way.
    pub fn tuning_mut(&mut self) -> &mut ReflowTuning {
        &mut self.tuning
    }

    /// Use these numbers from the next frame on.
    pub fn set_tuning(&mut self, tuning: ReflowTuning) {
        self.tuning = tuning;
    }

    /// What runs the motion's progress.
    pub fn clock(&self) -> ReflowClock {
        self.clock
    }

    /// Run the motion's progress on `clock` from now on.
    pub fn set_clock(&mut self, clock: ReflowClock) {
        self.clock = clock;
    }

    /// Under [`ReflowClock::Host`], draw the motion at progress `p`
    /// (clamped to 0..1) from the next frame on: 0 is exactly the page
    /// before the change, 1 exactly the page after. Ignored under the
    /// built-in clock. Ask the front end for a frame after it.
    pub fn set_progress(&mut self, p: f32) {
        self.host_progress = if p.is_nan() { 0.0 } else { p.clamp(0.0, 1.0) };
    }

    /// Whether a motion is waiting for its first frame or running.
    pub fn is_moving(&self) -> bool {
        self.pending.is_some() || self.running.is_some()
    }

    /// The motion running, if one is.
    pub fn current(&self) -> Option<&Rc<Reflow>> {
        self.running.as_ref().map(|r| &r.reflow)
    }

    /// How long the motion running takes, under the numbers now.
    pub fn length(&self) -> Option<Duration> {
        self.current().map(|r| r.length(&self.tuning))
    }

    /// The motion as the last frame drew it, while one runs: where its
    /// glyphs, blocks and tables were, and where any place of either page
    /// was ([`Moment`]).
    pub fn moment(&self) -> Option<&Moment> {
        self.moment.as_ref()
    }

    /// Finish the motion now: input arrived (a key, a click, a scroll),
    /// and is then handled against the page as it ends; or, under the
    /// host's clock, the host is done with it.
    pub fn finish(&mut self) {
        self.pending = None;
        self.running = None;
        self.moment = None;
        self.rescroll = false;
    }

    /// Whether the motion waiting or running animates a change of the
    /// presentation alone ([`crate::view::presentation`]): one a scroll
    /// takes over ([`Driver::take_over_scroll`]) rather than finishes.
    pub fn is_presentation_motion(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.presented)
            || self.running.as_ref().is_some_and(|r| r.presented)
    }

    /// The page scrolled while a presentation motion runs (a wheel, a
    /// gesture's autoscroll): from the next frame the motion goes on from
    /// where everything is drawn now to where it ends, over the band the
    /// new scroll shows, instead of ending. A motion of hiding and showing
    /// is finished, as a scroll always finished it. Nothing while nothing
    /// moves.
    pub fn take_over_scroll(&mut self) {
        if self.is_presentation_motion() {
            if self.running.is_some() {
                self.rescroll = true;
            }
        } else {
            self.finish();
        }
    }

    /// Run the last motion again from the start, at `now_ms`, if the page
    /// it ended on is still the one `layout` holds. Answers whether it
    /// did; the front end draws it from the next frame on.
    pub fn replay(&mut self, layout: &DocumentLayout, now_ms: u64) -> bool {
        match &self.last {
            Some(last) if self.enabled && last.key == layout_key(layout) => {
                self.running = Some(Running {
                    started_ms: now_ms,
                    ..last.clone()
                });
                self.host_progress = 0.0;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn drew(&mut self) {
        self.drawn = true;
    }

    fn progress(&self, running: &Running, now_ms: u64) -> f32 {
        match self.clock {
            ReflowClock::Host => self.host_progress,
            ReflowClock::Builtin => {
                let length = running.reflow.length_ms(&self.tuning).max(1.0);
                (now_ms.saturating_sub(running.started_ms) as f32 / length).clamp(0.0, 1.0)
            }
        }
    }

    fn moment_at(&self, now_ms: u64) -> Option<Moment> {
        let running = self.running.as_ref()?;
        let p = self.progress(running, now_ms);
        Some(Moment::new(running.reflow.clone(), p, &self.tuning))
    }

    pub(crate) fn notice(
        &mut self,
        layout: &mut DocumentLayout,
        scroll: f32,
        height: Option<f32>,
        now_ms: u64,
        snap: bool,
    ) {
        let snap_requested = layout.take_snap_request();
        if !self.enabled {
            return;
        }
        let changes = layout.reflow_changes();
        let (hiding, presentation, document, edits) = self.seen_kinds;
        let now = kinds(layout);
        self.seen_kinds = now;
        if changes == self.seen {
            if std::mem::take(&mut self.rescroll)
                && let Some(running) = &self.running
                && running.presented
            {
                let interrupted = self.moment_at(now_ms);
                let height = interrupted.as_ref().and_then(Moment::height).or(height);
                self.pending = Some(Pending {
                    snapshot: layout.reflow_snapshot_now(),
                    scroll,
                    started_ms: now_ms,
                    height,
                    interrupted,
                    presented: true,
                });
                self.running = None;
                self.moment = None;
                self.host_progress = 0.0;
            }
            return;
        }
        self.seen = changes;
        self.rescroll = false;
        let presented = now.1 != presentation;
        let edited = now.3 != edits;
        let snap =
            snap || snap_requested || !self.drawn || (presented && now.2 != document && !edited);
        let snapshot = layout.take_reflow_snapshot();
        let interrupted = if snap { None } else { self.moment_at(now_ms) };
        self.pending = None;
        self.running = None;
        self.moment = None;
        if snap {
            return;
        }
        if let Some(snapshot) = snapshot.filter(|s| s.change == changes) {
            let height = interrupted.as_ref().and_then(Moment::height).or(height);
            self.pending = Some(Pending {
                snapshot,
                scroll,
                started_ms: now_ms,
                height,
                interrupted,
                presented: presented && now.0 == hiding && !edited,
            });
            self.host_progress = 0.0;
        }
    }

    pub(crate) fn build(
        &mut self,
        layout: &mut DocumentLayout,
        scroll: f32,
        band: (f32, f32),
        theme: &Theme,
        height: Option<f32>,
        rules: bool,
    ) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let reflow = Reflow::new(
            &pending.snapshot,
            pending.scroll,
            layout,
            After {
                scroll,
                band,
                theme,
                fitted: pending.height.zip(height),
                rules,
                interrupted: pending.interrupted.as_ref(),
            },
        );
        self.running = reflow.map(|reflow| Running {
            reflow: Rc::new(reflow),
            started_ms: pending.started_ms,
            key: layout_key(layout),
            presented: pending.presented,
        });
        self.last.clone_from(&self.running);
    }

    pub(crate) fn drop_stale(&mut self, layout: &DocumentLayout) {
        if self
            .running
            .as_ref()
            .is_some_and(|running| running.key != layout_key(layout))
        {
            self.running = None;
            self.moment = None;
        }
    }

    pub(crate) fn advance(&mut self, now_ms: u64) -> Option<Moment> {
        let running = self.running.as_ref()?;
        let p = self.progress(running, now_ms);
        if self.clock == ReflowClock::Builtin && p >= 1.0 {
            self.running = None;
            self.moment = None;
            return None;
        }
        let moment = Moment::new(running.reflow.clone(), p, &self.tuning);
        self.moment = Some(moment.clone());
        Some(moment)
    }

    pub(crate) fn height_at(&self, now_ms: u64) -> Option<f32> {
        if let Some(pending) = &self.pending {
            return pending.height;
        }
        self.moment_at(now_ms)?.height()
    }

    pub(crate) fn wants_frames(&self) -> bool {
        self.pending.is_some() || (self.running.is_some() && self.clock == ReflowClock::Builtin)
    }
}
