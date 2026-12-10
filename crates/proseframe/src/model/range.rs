//! Code point ranges.

use std::fmt;

/// A half-open range `start..end` of positions in a document, in Unicode
/// code points, where block markers count as one position each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Range {
    /// First position covered.
    pub start: usize,
    /// One past the last position covered.
    pub end: usize,
}

impl Range {
    /// `start..end`. No ordering is enforced; a range with `end <= start` is empty.
    pub const fn new(start: usize, end: usize) -> Range {
        Range { start, end }
    }

    /// Number of positions covered.
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// True when the range covers no position.
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    /// True when `pos` lies inside the range.
    pub fn contains(&self, pos: usize) -> bool {
        self.start <= pos && pos < self.end
    }

    /// True when the two ranges share at least one position. Empty ranges
    /// intersect a range that contains their position (so a caret-sized
    /// change at `p` intersects the block holding `p`).
    pub fn intersects(&self, other: Range) -> bool {
        if self.is_empty() {
            return other.start <= self.start && self.start <= other.end;
        }
        if other.is_empty() {
            return self.start <= other.start && other.start <= self.end;
        }
        self.start < other.end && other.start < self.end
    }

    /// The common part of two ranges, if any.
    pub fn intersection(&self, other: Range) -> Option<Range> {
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        (start < end).then_some(Range { start, end })
    }

    /// The smallest range covering both.
    #[must_use]
    pub fn union(&self, other: Range) -> Range {
        Range {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }

    /// The range moved by `delta` positions, stopping at 0.
    #[must_use]
    pub fn shifted(&self, delta: isize) -> Range {
        Range {
            start: self.start.saturating_add_signed(delta),
            end: self.end.saturating_add_signed(delta),
        }
    }

    /// As a standard library range, for slicing.
    pub fn to_std(&self) -> std::ops::Range<usize> {
        self.start..self.end
    }
}

impl From<std::ops::Range<usize>> for Range {
    fn from(r: std::ops::Range<usize>) -> Range {
        Range {
            start: r.start,
            end: r.end,
        }
    }
}

impl From<Range> for std::ops::Range<usize> {
    fn from(r: Range) -> std::ops::Range<usize> {
        r.start..r.end
    }
}

impl PartialEq<std::ops::Range<usize>> for Range {
    fn eq(&self, other: &std::ops::Range<usize>) -> bool {
        self.start == other.start && self.end == other.end
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}
