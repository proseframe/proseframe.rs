use crate::model::{TabKind, TabStop};
use crate::view::shaper::{LineFragment, StyledRun};
use crate::view::typography::TabSize;

use super::Indent;

pub(super) const ROUNDS: usize = 4;
const SETTLED: f32 = 0.05;
const PAST: f32 = 0.01;
const FALLBACK_SPACE_EM: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tabbing<'a> {
    pub(super) size: TabSize,
    pub(super) stops: &'a [TabStop],
}

impl Tabbing<'_> {
    pub(super) const PLAIN: Tabbing<'static> = Tabbing {
        size: TabSize::Spaces(8.0),
        stops: &[],
    };
}

pub(super) fn tabs_in(text: &str) -> Vec<usize> {
    text.bytes()
        .enumerate()
        .filter(|&(_, byte)| byte == b'\t')
        .map(|(at, _)| at)
        .collect()
}

pub(super) fn as_spaces(text: &str) -> String {
    text.replace('\t', " ")
}

pub(super) fn runs_with(runs: &[StyledRun], tabs: &[usize], extra: &[f32]) -> Vec<StyledRun> {
    let mut out = Vec::with_capacity(runs.len() + 2 * tabs.len());
    let mut at = 0usize;
    let mut next = 0usize;
    for run in runs {
        let end = at + run.len;
        let mut from = at;
        while next < tabs.len() && tabs[next] < end {
            let tab = tabs[next];
            if tab >= from {
                if tab > from {
                    out.push(StyledRun {
                        len: tab - from,
                        ..*run
                    });
                }
                out.push(StyledRun {
                    len: 1,
                    letter_spacing: run.letter_spacing + extra[next],
                    ..*run
                });
                from = tab + 1;
            }
            next += 1;
        }
        if end > from || run.len == 0 {
            out.push(StyledRun {
                len: end - from,
                ..*run
            });
        }
        at = end;
    }
    out
}

pub(super) struct Grid<'a> {
    size: TabSize,
    font_size: f32,
    stops: &'a [TabStop],
    indent: Indent,
    first_rows: &'a [usize],
    wrap_width: f32,
}

impl<'a> Grid<'a> {
    pub(super) fn new(
        tabbing: Tabbing<'a>,
        (font_size, wrap_width): (f32, f32),
        indent: Indent,
        first_rows: &'a [usize],
    ) -> Grid<'a> {
        Grid {
            size: tabbing.size,
            font_size,
            stops: tabbing.stops,
            indent,
            first_rows,
            wrap_width,
        }
    }

    fn interval(&self, space: f32) -> f32 {
        let space = if space > 0.0 && space.is_finite() {
            space
        } else {
            self.font_size * FALLBACK_SPACE_EM
        };
        let interval = match self.size {
            TabSize::Spaces(count) => count * space,
            TabSize::Length(length) => length,
        };
        if interval.is_finite() && interval > 0.0 {
            interval
        } else {
            0.0
        }
    }

    fn indent_of(&self, row: usize) -> f32 {
        self.indent
            .of_row(row, row == 0 || self.first_rows.contains(&row))
    }

    fn hang(&self) -> Option<f32> {
        (self.indent.rest > self.indent.first).then_some(self.indent.rest)
    }

    fn stop_after(&self, at: f32, interval: f32, segment: Segment) -> f32 {
        let past = |position: f32| position > at + PAST;
        let explicit = self.stops.iter().find(|stop| past(stop.position)).copied();
        let hang = self
            .hang()
            .filter(|&hang| past(hang))
            .map(|position| TabStop {
                position,
                kind: TabKind::Start,
            });
        let stop = match (explicit, hang) {
            (Some(stop), Some(hang)) if hang.position < stop.position => Some(hang),
            (Some(stop), _) => Some(stop),
            (None, hang) => hang,
        };
        let target = match stop {
            Some(stop) => match stop.kind {
                TabKind::Start => stop.position,
                TabKind::Center => stop.position - segment.width / 2.0,
                TabKind::End => stop.position - segment.width,
                TabKind::Decimal => stop.position - segment.point.unwrap_or(segment.width),
            },
            None if interval > 0.0 => ((at + PAST) / interval).floor() * interval + interval,
            None => at,
        };
        target.min(self.wrap_width).max(at)
    }
}

#[derive(Clone, Copy)]
struct Segment {
    width: f32,
    point: Option<f32>,
}

fn segment_after(chars: &[char], xs: &[f32], from: usize) -> Segment {
    let end = chars[from..]
        .iter()
        .position(|&c| c == '\t')
        .map_or(chars.len(), |n| from + n);
    let ink = chars[from..end]
        .iter()
        .rposition(|c| !c.is_whitespace())
        .map_or(from, |n| from + n + 1);
    let x = |i: usize| xs.get(i).copied().unwrap_or(0.0);
    Segment {
        width: x(ink) - x(from),
        point: chars[from..ink]
            .iter()
            .position(|&c| c == '.')
            .map(|n| x(from + n) - x(from)),
    }
}

pub(super) fn walk(
    text: &str,
    fragments: &mut [LineFragment],
    (tabs, extra): (&[usize], &mut [f32]),
    space: &mut Option<f32>,
    grid: &Grid<'_>,
    place: bool,
) -> bool {
    let mut settled = true;
    for frag in fragments.iter_mut() {
        let bytes = frag.byte_range.clone();
        let first = tabs.partition_point(|&tab| tab < bytes.start);
        if tabs.get(first).is_none_or(|&tab| tab >= bytes.end) {
            continue;
        }
        let row_text = &text[bytes.clone()];
        let chars: Vec<char> = row_text.chars().collect();
        let starts: Vec<usize> = row_text.char_indices().map(|(b, _)| b).collect();
        let indent = grid.indent_of(frag.row);
        let mut delta = 0.0;
        for j in 0..chars.len() {
            if chars[j] != '\t' {
                continue;
            }
            let Ok(k) = tabs.binary_search(&(bytes.start + starts[j])) else {
                continue;
            };
            let x = |i: usize| frag.xs.get(i).copied().unwrap_or(0.0);
            let advance = x(j + 1) - x(j);
            let base = advance - extra[k];
            let interval = grid.interval(*space.get_or_insert(base));
            let at = x(j) + delta + indent;
            let segment = segment_after(&chars, &frag.xs, j + 1);
            let wanted = grid.stop_after(at, interval, segment) - at;
            extra[k] = wanted - base;
            let off = wanted - advance;
            if off.abs() > SETTLED {
                settled = false;
            }
            if place {
                for value in frag.xs.iter_mut().skip(j + 1) {
                    *value += off;
                }
            } else {
                delta += off;
            }
        }
    }
    settled
}
