use std::f32::consts::TAU;

use crate::view::layout::Rect;
use crate::view::typography::LineStyle;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Pattern {
    Solid,
    Dotted { dot: Option<f32>, gap: Option<f32> },
    Dashed,
    Double,
    Wavy,
}

impl From<LineStyle> for Pattern {
    fn from(style: LineStyle) -> Pattern {
        match style {
            LineStyle::Solid => Pattern::Solid,
            LineStyle::Dotted => Pattern::Dotted {
                dot: None,
                gap: None,
            },
            LineStyle::Dashed => Pattern::Dashed,
            LineStyle::Double => Pattern::Double,
            LineStyle::Wavy => Pattern::Wavy,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wave {
    pub(crate) thickness: f32,
    pub(crate) wavelength: f32,
    pub(crate) phase: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Piece {
    pub(crate) rect: Rect,
    pub(crate) radius: f32,
    pub(crate) wave: Option<Wave>,
}

fn amplitude(thickness: f32) -> f32 {
    thickness.max(1.0)
}

fn wavelength(thickness: f32) -> f32 {
    6.0 * amplitude(thickness)
}

impl Pattern {
    pub(crate) fn half_band(self, thickness: f32) -> f32 {
        match self {
            Pattern::Double => 1.5 * thickness,
            Pattern::Wavy => amplitude(thickness) + thickness / 2.0,
            _ => thickness / 2.0,
        }
    }

    pub(crate) fn pieces_skipping(
        self,
        span: (f32, f32),
        (top, middle): (f32, f32),
        thickness: f32,
        gaps: impl FnOnce((f32, f32)) -> Vec<(f32, f32)>,
        out: &mut Vec<Piece>,
    ) {
        let half = self.half_band(thickness);
        let spans = spans_between(span, &gaps((middle - half, middle + half)), thickness);
        out.clear();
        self.pieces(span, top, thickness, &spans, out);
    }

    pub(crate) fn pieces(
        self,
        (x0, x1): (f32, f32),
        top: f32,
        thickness: f32,
        spans: &[(f32, f32)],
        out: &mut Vec<Piece>,
    ) {
        let rect = |x: f32, top: f32, width: f32, radius: f32| Piece {
            rect: Rect::new(x, top, width, thickness),
            radius,
            wave: None,
        };
        match self {
            Pattern::Solid => {
                for &(a, b) in spans {
                    out.push(rect(a, top, b - a, 0.0));
                }
            }
            Pattern::Double => {
                for &(a, b) in spans {
                    out.push(rect(a, top - thickness, b - a, 0.0));
                    out.push(rect(a, top + thickness, b - a, 0.0));
                }
            }
            Pattern::Dotted { dot, gap } => {
                let dot = dot.unwrap_or((2.0 * thickness).max(1.0));
                let gap = gap.unwrap_or(dot);
                repeat((x0, x1), (dot, gap), spans, |x, width| {
                    out.push(rect(x, top, width, thickness / 2.0));
                });
            }
            Pattern::Dashed => {
                let dash = (3.0 * thickness).max(3.0);
                let gap = (2.0 * thickness).max(2.0);
                repeat((x0, x1), (dash, gap), spans, |x, width| {
                    out.push(rect(x, top, width, 0.0));
                });
            }
            Pattern::Wavy => {
                let half = self.half_band(thickness);
                let middle = top + thickness / 2.0;
                let wavelength = wavelength(thickness);
                for &(a, b) in spans {
                    out.push(Piece {
                        rect: Rect::new(a, middle - half, b - a, 2.0 * half),
                        radius: 0.0,
                        wave: Some(Wave {
                            thickness,
                            wavelength,
                            phase: (a - x0).rem_euclid(wavelength),
                        }),
                    });
                }
            }
        }
    }
}

fn repeat(
    (x0, x1): (f32, f32),
    (on, off): (f32, f32),
    spans: &[(f32, f32)],
    mut push: impl FnMut(f32, f32),
) {
    let whole = spans.len() == 1 && spans[0] == (x0, x1);
    let mut x = x0;
    while x < x1 {
        if whole {
            push(x, on.min(x1 - x));
        } else {
            for &(a, b) in spans {
                let (lo, hi) = (x.max(a), (x + on).min(b));
                if hi > lo {
                    push(lo, hi - lo);
                }
            }
        }
        x += on + off;
    }
}

pub(crate) fn spans_between(
    (x0, x1): (f32, f32),
    gaps: &[(f32, f32)],
    least: f32,
) -> Vec<(f32, f32)> {
    let mut spans = vec![(x0, x1)];
    for &(a, b) in gaps {
        if b <= a {
            continue;
        }
        spans = spans
            .into_iter()
            .flat_map(|(lo, hi)| {
                if b <= lo || a >= hi {
                    return vec![(lo, hi)];
                }
                let mut left = Vec::new();
                if a > lo {
                    left.push((lo, a));
                }
                if b < hi {
                    left.push((b, hi));
                }
                left
            })
            .collect();
    }
    if !gaps.is_empty() {
        spans.retain(|(a, b)| b - a >= least);
    }
    spans
}

pub(crate) fn wave_points(rect: Rect, wave: Wave) -> Vec<(f32, f32)> {
    let amplitude = ((rect.height - wave.thickness) / 2.0).max(0.0);
    let middle = rect.y + rect.height / 2.0;
    let step = wave.wavelength / 12.0;
    let y = |x: f32| middle + amplitude * (TAU * (x - rect.x + wave.phase) / wave.wavelength).sin();
    let right = rect.x + rect.width;
    let mut points = Vec::new();
    let mut x = rect.x;
    while x < right {
        points.push((x, y(x)));
        x += step;
    }
    points.push((right, y(right)));
    points
}
