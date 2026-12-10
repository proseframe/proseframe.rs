use std::time::Duration;

use super::curve::{Curve, Spring};

/// A stretch of the motion's progress, 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    /// Where it starts, 0..1.
    pub start: f32,
    /// Where it ends, 0..1. A part on a [`Spring`] does not use it: it
    /// runs from `start` until it settles.
    pub end: f32,
}

impl Span {
    /// The whole motion.
    pub const WHOLE: Span = Span {
        start: 0.0,
        end: 1.0,
    };

    /// A span from `start` to `end`.
    pub const fn new(start: f32, end: f32) -> Span {
        Span { start, end }
    }

    /// How far through the span the motion is at progress `p`, 0..1: 0
    /// at or before its start, 1 at or after its end (and at the end of
    /// the motion, whatever the span).
    pub fn local(self, p: f32) -> f32 {
        if p <= 0.0 {
            return 0.0;
        }
        if p >= 1.0 {
            return 1.0;
        }
        let width = self.end - self.start;
        if width <= 1e-6 {
            return if p >= self.end { 1.0 } else { 0.0 };
        }
        ((p - self.start) / width).clamp(0.0, 1.0)
    }

    pub(crate) fn mirrored(self) -> Span {
        Span::new(1.0 - self.end, 1.0 - self.start)
    }

    pub(crate) fn within(self, outer: Span) -> Span {
        let width = outer.end - outer.start;
        Span::new(
            outer.start + self.start * width,
            outer.start + self.end * width,
        )
    }
}

/// When a fade runs against the slide it goes with, said of hiding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// The fade first, then the slide (hiding: the words go, then the
    /// gap closes; showing: the gap opens, then the words come).
    Before,
    /// Together, over the whole motion.
    During,
    /// The slide first, then the fade (hiding: the gap closes under the
    /// words, then they go; showing: the words come, then the gap opens
    /// around them).
    After,
}

impl Order {
    /// Every order, in the order a control cycles through them.
    pub const ALL: [Order; 3] = [Order::Before, Order::During, Order::After];

    /// The order's name, for a readout.
    pub fn name(self) -> &'static str {
        match self {
            Order::Before => "fade before slide",
            Order::During => "fade during slide",
            Order::After => "fade after slide",
        }
    }

    /// The next order in [`Order::ALL`], wrapping (`step` 1 or -1).
    #[must_use]
    pub fn cycled(self, step: i32) -> Order {
        let at = Order::ALL.iter().position(|o| *o == self).unwrap_or(0) as i32;
        let n = Order::ALL.len() as i32;
        Order::ALL[(at + step).rem_euclid(n) as usize]
    }
}

/// How a fade and its slide share the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phasing {
    /// Which goes first, said of hiding; showing is the mirror.
    pub order: Order,
    /// The share of the motion the fade takes when it does not run with
    /// the slide, 0.05..1.
    pub fade_share: f32,
    /// When the two run in sequence, how much of the fade the slide
    /// overlaps: 0 one after the other, 1 both from the start.
    pub overlap: f32,
}

impl Phasing {
    /// The fade's span and the slide's, for hiding or (`showing`) for
    /// showing, which plays the same timeline backwards.
    pub fn spans(&self, showing: bool) -> (Span, Span) {
        let share = self.fade_share.clamp(0.05, 1.0);
        let overlap = self.overlap.clamp(0.0, 1.0);
        let (fade, slide) = match self.order {
            Order::During => (Span::WHOLE, Span::WHOLE),
            Order::Before => (
                Span::new(0.0, share),
                Span::new(share * (1.0 - overlap), 1.0),
            ),
            Order::After => (
                Span::new(1.0 - share, 1.0),
                Span::new(0.0, 1.0 - share + share * overlap),
            ),
        };
        if showing {
            (fade.mirrored(), slide.mirrored())
        } else {
            (fade, slide)
        }
    }
}

/// Every number of the motion. `ReflowTuning::default()` is Proseframe's
/// own choice; change any field, during a motion too (the next frame
/// reads it).
///
/// Every field is public and none is hidden, so a look written as a
/// struct literal names them all and a field added later does not compile
/// there until it is chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct ReflowTuning {
    /// How long the whole motion takes at real speed, in milliseconds,
    /// when neither curve is a [`Spring`]. 420 by default.
    pub duration_ms: f32,
    /// The curve every movement follows within its span: blocks sliding,
    /// pieces of text sliding along their rows and changing lines, and the
    /// height of a view fitted to its content. [`Curve::Emphasized`] by
    /// default.
    pub movement: Curve,
    /// The curve every fade follows within its span. [`Curve::Linear`] by
    /// default.
    pub fade: Curve,
    /// How far a piece that changes lines travels along its line while
    /// it fades out of the old one and into the new one, in pixels. 16 by
    /// default.
    pub line_travel: f32,
    /// How much a line change's two halves overlap: 0 the piece leaves
    /// its old line and then enters its new one, 1 both over the whole
    /// slide (a crossfade). 0.5 by default.
    pub line_overlap: f32,
    /// Hidden or shown words against the gap closing or opening.
    pub words: Phasing,
    /// Blocks hidden or shown whole against the page sliding.
    pub blocks: Phasing,
    /// How many times slower than real speed the motion runs: 1 (the
    /// default) is real speed, 6 a slow motion to look at it by. A spring
    /// runs as many times slower too.
    pub slow_motion: f32,
}

impl Default for ReflowTuning {
    fn default() -> ReflowTuning {
        ReflowTuning {
            duration_ms: 420.0,
            movement: Curve::Emphasized,
            fade: Curve::Linear,
            line_travel: 16.0,
            line_overlap: 0.5,
            words: Phasing {
                order: Order::Before,
                fade_share: 0.45,
                overlap: 0.35,
            },
            blocks: Phasing {
                order: Order::Before,
                fade_share: 0.4,
                overlap: 0.4,
            },
            slow_motion: 1.0,
        }
    }
}

impl ReflowTuning {
    pub(crate) fn slowness(&self) -> f32 {
        if self.slow_motion.is_finite() {
            self.slow_motion.max(0.01)
        } else {
            1.0
        }
    }

    /// The spans of a motion's parts: the timeline of a motion that shows
    /// more words than it hides (`words_growing`), more blocks than it
    /// folds (`blocks_growing`), and folds or unfolds any block at all
    /// (`folds`; the page then slides on the blocks' timeline).
    pub fn timeline(&self, words_growing: bool, blocks_growing: bool, folds: bool) -> Timeline {
        let (word_fade, along) = self.words.spans(words_growing);
        let (block_fade, block_slide) = self.blocks.spans(blocks_growing);
        let vertical = if folds { block_slide } else { along };
        let overlap = self.line_overlap.clamp(0.0, 1.0);
        Timeline {
            vertical,
            along,
            word_fade,
            block_fade,
            leave: Span::new(0.0, (1.0 + overlap) / 2.0).within(along),
            enter: Span::new((1.0 - overlap) / 2.0, 1.0).within(along),
            words: true,
            line_changes: true,
            folds,
        }
    }

    /// How long a motion with `timeline` takes, slow motion included, in
    /// milliseconds: [`ReflowTuning::duration_ms`] when neither curve is a
    /// spring; otherwise as long as the springs need, each starting where
    /// its span starts and running until it settles.
    pub fn length_ms(&self, timeline: &Timeline) -> f32 {
        let slow = self.slowness();
        let springs: Vec<(&Spring, f32)> = [
            (&self.movement, timeline.movement_starts()),
            (&self.fade, timeline.fade_starts()),
        ]
        .into_iter()
        .filter_map(|(curve, start)| Some((curve.spring()?, start?)))
        .collect();
        if springs.is_empty() {
            let duration = if self.duration_ms.is_finite() {
                self.duration_ms
            } else {
                420.0
            };
            return duration.max(1.0) * slow;
        }
        springs
            .into_iter()
            .map(|(spring, start)| spring.settle_ms() / (1.0 - start.clamp(0.0, 0.95)))
            .fold(1.0f32, f32::max)
            * slow
    }

    /// [`ReflowTuning::length_ms`] as a [`Duration`].
    pub fn length(&self, timeline: &Timeline) -> Duration {
        Duration::from_secs_f32(self.length_ms(timeline) / 1000.0)
    }
}

/// The spans of one motion's parts ([`ReflowTuning::timeline`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    /// Blocks sliding up or down, every piece's vertical movement, and
    /// the height of a view fitted to its content.
    pub vertical: Span,
    /// Pieces sliding along their rows.
    pub along: Span,
    /// Words hidden or shown fading.
    pub word_fade: Span,
    /// Blocks hidden or shown whole fading.
    pub block_fade: Span,
    /// A piece leaving its old line.
    pub leave: Span,
    /// A piece entering its new line.
    pub enter: Span,
    /// The motion hides or shows words: [`Timeline::word_fade`] is used.
    pub words: bool,
    /// Some piece changes lines: [`Timeline::leave`] and
    /// [`Timeline::enter`] are used.
    pub line_changes: bool,
    /// Some block is hidden or shown whole: [`Timeline::block_fade`] is
    /// used, and the page slides on the blocks' timeline.
    pub folds: bool,
}

impl Timeline {
    fn movement_starts(&self) -> Option<f32> {
        let lines = [self.leave, self.enter];
        let used: &[Span] = if self.line_changes { &lines } else { &[] };
        latest([self.vertical, self.along].iter().chain(used))
    }

    fn fade_starts(&self) -> Option<f32> {
        let mut used = Vec::new();
        if self.words {
            used.push(self.word_fade);
        }
        if self.folds {
            used.push(self.block_fade);
        }
        if self.line_changes {
            used.extend([self.leave, self.enter]);
        }
        latest(used.iter())
    }
}

fn latest<'a>(spans: impl Iterator<Item = &'a Span>) -> Option<f32> {
    spans.map(|s| s.start).reduce(f32::max)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Eval {
    /// The motion's progress, 0..1.
    pub p: f32,
    /// The movements: vertical, along the rows, leaving a line, entering
    /// one. 0..1, past either end while a spring overshoots.
    pub vertical: f32,
    pub along: f32,
    pub leave: f32,
    pub enter: f32,
    /// The fades, 0..1: a piece leaving its line, one entering, the words,
    /// the blocks.
    pub leave_fade: f32,
    pub enter_fade: f32,
    pub words: f32,
    pub blocks: f32,
    /// What is left of a motion this one took over mid-flight: a place it
    /// was drawn at is `δ × carry.0 + v × carry.1` away from where this
    /// motion has it, and an opacity `δ × carry.2` (see
    /// [`super::motion::Offset`]).
    pub carry: (f32, f32, f32),
    /// How far a piece changing lines travels along it.
    pub travel: f32,
}

impl Eval {
    pub(crate) fn new(p: f32, timeline: &Timeline, tuning: &ReflowTuning) -> Eval {
        let p = if p.is_nan() { 0.0 } else { p.clamp(0.0, 1.0) };
        let length = tuning.length_ms(timeline);
        let slow = tuning.slowness();
        let t = p * length;
        let part = |curve: &Curve, span: Span| -> f32 {
            if p <= 0.0 {
                return 0.0;
            }
            if p >= 1.0 {
                return 1.0;
            }
            match curve {
                Curve::Spring(spring) => {
                    let into = t - span.start * length;
                    if into <= 0.0 {
                        0.0
                    } else {
                        spring.position(into / slow)
                    }
                }
                curve => curve.at(span.local(p)),
            }
        };
        let fade = |span: Span| part(&tuning.fade, span).clamp(0.0, 1.0);
        let timeline = *timeline;
        let movement = |span: Span| part(&tuning.movement, span);
        let carry = if p >= 1.0 {
            (0.0, 0.0, 0.0)
        } else {
            let (a, b) = match &tuning.movement {
                Curve::Spring(spring) => {
                    let (a, b) = spring.response(t / slow);
                    (a, b * slow)
                }
                curve => (1.0 - curve.at(p), 0.0),
            };
            let alpha = match &tuning.fade {
                Curve::Spring(spring) => spring.response(t / slow).0.clamp(0.0, 1.0),
                curve => 1.0 - curve.at(p),
            };
            (a, b, alpha)
        };
        Eval {
            p,
            vertical: movement(timeline.vertical),
            along: movement(timeline.along),
            leave: movement(timeline.leave),
            enter: movement(timeline.enter),
            leave_fade: fade(timeline.leave),
            enter_fade: fade(timeline.enter),
            words: fade(timeline.word_fade),
            blocks: fade(timeline.block_fade),
            carry,
            travel: if tuning.line_travel.is_finite() {
                tuning.line_travel
            } else {
                0.0
            },
        }
    }
}
