use std::fmt;
use std::rc::Rc;

/// How one part of the motion gets from its start (0) to its end (1):
/// what [`ReflowTuning::movement`](super::ReflowTuning::movement) moves
/// everything by and [`ReflowTuning::fade`](super::ReflowTuning::fade)
/// fades everything by.
///
/// Three kinds:
///
/// - **A named curve or a cubic Bézier**, over the part's
///   [`Span`](super::Span) of the motion's duration
///   ([`ReflowTuning::duration_ms`](super::ReflowTuning::duration_ms)).
/// - **A [`Spring`]**, which runs on its own physics: it starts where its
///   span starts and lasts until it settles, so the motion is as long as
///   its springs need and `duration_ms` is not used. A movement on a
///   spring may overshoot its end; a fade on one is clamped to 0..1.
/// - **Your own function** ([`Curve::custom`]), called with the part's
///   progress 0..1.
///
/// Whatever the curve, the motion starts exactly on the page before the
/// change and ends exactly on the page after it: a curve's value at 0 is
/// taken as 0 and at 1 as 1.
#[derive(Clone, Debug, PartialEq)]
pub enum Curve {
    /// Constant speed.
    Linear,
    /// Cubic ease-in-out: a soft start and a soft landing.
    InOutCubic,
    /// Cubic ease-out: at full speed at once, a soft landing.
    OutCubic,
    /// Quintic ease-out: a quicker start and a longer settle.
    OutQuint,
    /// CSS `cubic-bezier(0.2, 0, 0, 1)`: a gentle start, most of the
    /// distance early, a long settle (Material's "emphasized").
    Emphasized,
    /// CSS `cubic-bezier(x1, y1, x2, y2)`: the curve through `(0, 0)`,
    /// the two control points and `(1, 1)`. `x1` and `x2` are kept in
    /// 0..1, as CSS requires; `y1` and `y2` may leave it, for a curve that
    /// overshoots.
    Bezier(f32, f32, f32, f32),
    /// A physical spring: it settles by itself, and its length comes from
    /// its physics rather than a duration.
    Spring(Spring),
    /// A function of your own ([`Curve::custom`]).
    Custom(CustomCurve),
}

impl Curve {
    /// The named curves, in the order a control cycles through them
    /// ([`Curve::cycled`]).
    pub const NAMED: [Curve; 5] = [
        Curve::Linear,
        Curve::InOutCubic,
        Curve::OutCubic,
        Curve::OutQuint,
        Curve::Emphasized,
    ];

    /// A curve of your own: `f` is called with the part's progress, 0..1,
    /// and answers how far along the part is. It may leave 0..1 in
    /// between (a movement overshoots by as much; a fade is clamped).
    ///
    /// ```
    /// use proseframe::view::reflow::Curve;
    ///
    /// // Ease-out sine.
    /// let curve = Curve::custom(|t| (t * std::f32::consts::FRAC_PI_2).sin());
    /// assert!((curve.at(0.5) - 0.7071).abs() < 1e-3);
    /// ```
    pub fn custom(f: impl Fn(f32) -> f32 + 'static) -> Curve {
        Curve::Custom(CustomCurve(Rc::new(f)))
    }

    /// The curve's name, for a readout: a named curve's own, or `bezier`,
    /// `spring` or `custom`.
    pub fn name(&self) -> &'static str {
        match self {
            Curve::Linear => "linear",
            Curve::InOutCubic => "in-out cubic",
            Curve::OutCubic => "out cubic",
            Curve::OutQuint => "out quint",
            Curve::Emphasized => "emphasized (0.2, 0, 0, 1)",
            Curve::Bezier(..) => "bezier",
            Curve::Spring(_) => "spring",
            Curve::Custom(_) => "custom",
        }
    }

    /// The next of [`Curve::NAMED`] after this one, wrapping (`step` 1 or
    /// -1). A curve that is not named starts from the first.
    #[must_use]
    pub fn cycled(&self, step: i32) -> Curve {
        let n = Curve::NAMED.len() as i32;
        let at = Curve::NAMED.iter().position(|c| c == self);
        let next = match at {
            Some(at) => (at as i32 + step).rem_euclid(n).unsigned_abs() as usize,
            None => 0,
        };
        Curve::NAMED[next].clone()
    }

    /// The spring, when this is one.
    pub fn spring(&self) -> Option<&Spring> {
        match self {
            Curve::Spring(spring) => Some(spring),
            _ => None,
        }
    }

    /// How far along a part on this curve is at its own progress `t`,
    /// clamped to 0..1: exactly 0 at 0 and exactly 1 at 1.
    ///
    /// A spring is shown here stretched over 0..1, settled at 1
    /// ([`Spring::settle_ms`]); in a motion it runs in real time instead
    /// (see [`Curve`]).
    pub fn at(&self, t: f32) -> f32 {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        if t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        let value = match self {
            Curve::Linear => t,
            Curve::InOutCubic => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            Curve::OutCubic => 1.0 - (1.0 - t).powi(3),
            Curve::OutQuint => 1.0 - (1.0 - t).powi(5),
            Curve::Emphasized => cubic_bezier((0.2, 0.0), (0.0, 1.0), t),
            Curve::Bezier(x1, y1, x2, y2) => {
                cubic_bezier((x1.clamp(0.0, 1.0), *y1), (x2.clamp(0.0, 1.0), *y2), t)
            }
            Curve::Spring(spring) => spring.position(t * spring.settle_ms()),
            Curve::Custom(curve) => (curve.0)(t),
        };
        if value.is_finite() { value } else { t }
    }
}

/// A function of a developer's own, as a [`Curve`] ([`Curve::custom`]).
/// Two are equal when they are the same function value, cloned.
#[derive(Clone)]
pub struct CustomCurve(Rc<dyn Fn(f32) -> f32>);

impl fmt::Debug for CustomCurve {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CustomCurve(..)")
    }
}

impl PartialEq for CustomCurve {
    fn eq(&self, other: &CustomCurve) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

fn cubic_bezier((x1, y1): (f32, f32), (x2, y2): (f32, f32), x: f32) -> f32 {
    let curve = |a: f32, b: f32, s: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    };
    let slope = |a: f32, b: f32, s: f32| {
        let r = 1.0 - s;
        3.0 * r * r * a + 6.0 * r * s * (b - a) + 3.0 * s * s * (1.0 - b)
    };
    let mut s = x;
    for _ in 0..8 {
        let error = curve(x1, x2, s) - x;
        if error.abs() < 1e-5 {
            return curve(y1, y2, s);
        }
        let d = slope(x1, x2, s);
        if d.abs() < 1e-6 {
            break;
        }
        s = (s - error / d).clamp(0.0, 1.0);
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    s = x;
    for _ in 0..40 {
        if curve(x1, x2, s) < x {
            lo = s;
        } else {
            hi = s;
        }
        s = (lo + hi) / 2.0;
    }
    curve(y1, y2, s)
}

/// The longest a spring is let run, in milliseconds: one with no damping
/// never settles, and is stopped here.
pub const MAX_SPRING_MS: f32 = 10_000.0;

/// A damped spring pulling a part of the motion from where it starts to
/// where it ends: a mass on a spring with a damper, released from rest.
///
/// The numbers are the ones CSS and animation libraries use (SwiftUI's
/// interpolating spring, Framer Motion, react-spring): `stiffness` in
/// newtons per meter, `damping` in newton-seconds per meter, `mass` in
/// kilograms, time in seconds. A higher stiffness is a quicker spring, a
/// higher damping a calmer one; at `damping = 2 √(stiffness × mass)` it
/// is critically damped and comes to rest without passing its end, below
/// that it overshoots and swings back ([`Spring::damping_ratio`]).
///
/// It settles by itself: when it is within [`Spring::rest`] of its end,
/// moving no faster than that, it has arrived ([`Spring::settle_ms`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// How hard it pulls toward its end, above 0. 300 by default.
    pub stiffness: f32,
    /// How hard its motion is resisted, 0 or more (0 never settles, and
    /// is stopped after [`MAX_SPRING_MS`]). 30 by default: a little under
    /// critical, so it overshoots by about half a percent.
    pub damping: f32,
    /// The mass it moves, above 0. 1 by default.
    pub mass: f32,
    /// How near its end, as a share of the distance, and how slow, in the
    /// same share per natural period, it must be to count as settled.
    /// 0.001 by default: a tenth of a pixel on a hundred-pixel slide.
    pub rest: f32,
}

impl Default for Spring {
    fn default() -> Spring {
        Spring::new(300.0, 30.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct Physics {
    omega: f32,
    zeta: f32,
    rest: f32,
}

impl Spring {
    /// A spring of this stiffness, damping and mass, settled at the
    /// default [`Spring::rest`].
    pub const fn new(stiffness: f32, damping: f32, mass: f32) -> Spring {
        Spring {
            stiffness,
            damping,
            mass,
            rest: 0.001,
        }
    }

    /// The damping ratio: below 1 it overshoots, at 1 it is critically
    /// damped, above 1 it creeps in.
    pub fn damping_ratio(&self) -> f32 {
        self.physics().zeta
    }

    fn physics(&self) -> Physics {
        let finite = |v: f32, default: f32| if v.is_finite() { v } else { default };
        let stiffness = finite(self.stiffness, 300.0).max(1e-3);
        let mass = finite(self.mass, 1.0).max(1e-4);
        let damping = finite(self.damping, 30.0).max(0.0);
        Physics {
            omega: (stiffness / mass).sqrt(),
            zeta: damping / (2.0 * (stiffness * mass).sqrt()),
            rest: finite(self.rest, 0.001).clamp(1e-6, 0.5),
        }
    }

    fn solve(&self, y0: f32, v0: f32, t: f32) -> (f32, f32) {
        let Physics { omega, zeta, .. } = self.physics();
        let t = t.max(0.0);
        if (zeta - 1.0).abs() <= 1e-4 {
            let a = y0;
            let b = v0 + omega * y0;
            let e = (-omega * t).exp();
            ((a + b * t) * e, (b - omega * (a + b * t)) * e)
        } else if zeta < 1.0 {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let a = y0;
            let b = (v0 + zeta * omega * y0) / wd;
            let e = (-zeta * omega * t).exp();
            let (sin, cos) = (wd * t).sin_cos();
            let y = e * (a * cos + b * sin);
            let v = e * (-zeta * omega * (a * cos + b * sin) + wd * (b * cos - a * sin));
            (y, v)
        } else {
            let s = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega * (zeta - s);
            let r2 = -omega * (zeta + s);
            let c2 = (v0 - r1 * y0) / (r2 - r1);
            let c1 = y0 - c2;
            let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
            (c1 * e1 + c2 * e2, r1 * c1 * e1 + r2 * c2 * e2)
        }
    }

    /// How far along it is `t_ms` after it is released from rest at 0
    /// toward 1: 0 at the start, 1 once settled, past 1 while it
    /// overshoots.
    pub fn position(&self, t_ms: f32) -> f32 {
        if t_ms >= self.settle_ms() {
            return 1.0;
        }
        1.0 + self.solve(-1.0, 0.0, t_ms / 1000.0).0
    }

    /// How fast it moves `t_ms` after it is released, in its distance per
    /// millisecond.
    pub fn velocity(&self, t_ms: f32) -> f32 {
        if t_ms >= self.settle_ms() {
            return 0.0;
        }
        self.solve(-1.0, 0.0, t_ms / 1000.0).1 / 1000.0
    }

    pub(crate) fn response(&self, t_ms: f32) -> (f32, f32) {
        if t_ms >= self.settle_ms() {
            return (0.0, 0.0);
        }
        let t = t_ms / 1000.0;
        let a = self.solve(1.0, 0.0, t).0;
        let b = self.solve(0.0, 1000.0, t).0;
        (a, b)
    }

    /// How long it takes to settle from rest, in milliseconds: from then
    /// on it stays within [`Spring::rest`] of its end, no faster than
    /// that. At most [`MAX_SPRING_MS`].
    ///
    /// Read from the envelope its swings stay inside, which is exact for
    /// a spring with no overshoot and a little generous for one with
    /// (it may count the last swing that stays inside the threshold).
    pub fn settle_ms(&self) -> f32 {
        let Physics { omega, zeta, rest } = self.physics();
        let seconds = if (zeta - 1.0).abs() <= 1e-4 {
            let f = |t: f32| (2.0 + omega * t) * (-omega * t).exp() - rest;
            let mut hi = 1.0 / omega;
            while f(hi) > 0.0 && hi < MAX_SPRING_MS / 1000.0 {
                hi *= 2.0;
            }
            let mut lo = 0.0;
            for _ in 0..48 {
                let mid = (lo + hi) / 2.0;
                if f(mid) > 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            hi
        } else if zeta < 1.0 {
            if zeta <= 1e-6 {
                return MAX_SPRING_MS;
            }
            let amplitude = 1.0 / (1.0 - zeta * zeta).sqrt();
            (amplitude / rest).ln() / (zeta * omega)
        } else {
            let s = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega * (zeta - s);
            let r2 = -omega * (zeta + s);
            let c2 = r1 / (r2 - r1);
            let c1 = -1.0 - c2;
            let amplitude =
                (c1.abs() + c2.abs()).max((r1 * c1).abs() / omega + (r2 * c2).abs() / omega);
            (amplitude / rest).ln() / -r1
        };
        (seconds * 1000.0).clamp(0.0, MAX_SPRING_MS)
    }
}
