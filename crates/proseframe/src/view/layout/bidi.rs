use std::ops::Range;

use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};

use crate::model::TextDirection;
use crate::view::shaper::{GlyphIndex, LineFragment, PaintLine, ShapeRequest, Shaper};

use super::Piece;
use super::hyphenated::with_hyphen;

const TOUCHING: f32 = 0.01;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run {
    pub(crate) chars: Range<usize>,
    pub(crate) rtl: bool,
    pub(crate) offset: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Visual {
    pub(crate) rtl: bool,
    pub(crate) rows: Vec<Vec<Run>>,
}

impl Visual {
    pub(crate) fn row(&self, row: usize) -> &[Run] {
        self.rows.get(row).map_or(&[], Vec::as_slice)
    }
}

pub(crate) fn has_rtl_text(text: &str) -> bool {
    text.chars().any(|c| {
        c >= '\u{590}'
            && matches!(
                bidi_class(c),
                BidiClass::R
                    | BidiClass::AL
                    | BidiClass::AN
                    | BidiClass::RLE
                    | BidiClass::RLO
                    | BidiClass::RLI
                    | BidiClass::FSI
            )
    })
}

fn offset_of(frag: &LineFragment, c: usize) -> f32 {
    let i = c.saturating_sub(frag.char_range.start);
    frag.xs
        .get(i)
        .or_else(|| frag.xs.last())
        .copied()
        .unwrap_or(0.0)
}

fn run_of(runs: &[Run], c: usize) -> Option<&Run> {
    runs.iter().find(|run| run.chars.contains(&c))
}

fn run_left(frag: &LineFragment, run: &Run) -> f32 {
    frag.xs.first().copied().unwrap_or(0.0) + run.offset
}

pub(crate) fn char_edges(frag: &LineFragment, runs: &[Run], c: usize) -> (f32, f32) {
    let (x0, x1) = (offset_of(frag, c), offset_of(frag, c + 1));
    let Some(run) = run_of(runs, c) else {
        return (x0, x1);
    };
    let left = run_left(frag, run);
    if run.rtl {
        let right = left + offset_of(frag, run.chars.end) - x0;
        (right - (x1 - x0), right)
    } else {
        let left = left + x0 - offset_of(frag, run.chars.start);
        (left, left + (x1 - x0))
    }
}

pub(crate) fn char_is_rtl(runs: &[Run], c: usize) -> bool {
    run_of(runs, c).is_some_and(|run| run.rtl)
}

pub(crate) fn spans(frag: &LineFragment, runs: &[Run], chars: Range<usize>) -> Vec<(f32, f32)> {
    let (a, b) = (chars.start, chars.end);
    if a >= b {
        return Vec::new();
    }
    if runs.is_empty() {
        return vec![(offset_of(frag, a), offset_of(frag, b))];
    }
    let mut out: Vec<(f32, f32)> = Vec::new();
    for run in runs {
        let (s, e) = (a.max(run.chars.start), b.min(run.chars.end));
        if s >= e {
            continue;
        }
        let (first, last) = (char_edges(frag, runs, s), char_edges(frag, runs, e - 1));
        let (x0, x1) = if run.rtl {
            (last.0, first.1)
        } else {
            (first.0, last.1)
        };
        match out.last_mut() {
            Some(prev) if (prev.1 - x0).abs() <= TOUCHING => prev.1 = x1,
            _ => out.push((x0, x1)),
        }
    }
    out
}

pub(crate) fn caret_x(frag: &LineFragment, runs: &[Run], offset: usize, upstream: bool) -> f32 {
    let (s, e) = (frag.char_range.start, frag.char_range.end);
    if runs.is_empty() || s == e {
        return offset_of(frag, offset);
    }
    let offset = offset.clamp(s, e);
    let before = offset > s && (upstream || offset == e);
    if before {
        let c = offset - 1;
        let (left, right) = char_edges(frag, runs, c);
        if char_is_rtl(runs, c) { left } else { right }
    } else {
        let (left, right) = char_edges(frag, runs, offset);
        if char_is_rtl(runs, offset) {
            right
        } else {
            left
        }
    }
}

pub(crate) fn hit(frag: &LineFragment, runs: &[Run], x: f32) -> (usize, bool) {
    let (s, e) = (frag.char_range.start, frag.char_range.end);
    let mut best: Option<(usize, f32, f32, f32)> = None;
    for run in runs {
        for c in run.chars.clone() {
            let (left, right) = char_edges(frag, runs, c);
            let distance = if x < left {
                left - x
            } else if x >= right {
                x - right
            } else {
                0.0
            };
            if best.is_none_or(|(_, _, _, d)| distance < d) {
                best = Some((c, left, right, distance));
            }
        }
    }
    let Some((c, left, right, _)) = best else {
        return (s.min(e), false);
    };
    let leading = (x < (left + right) / 2.0) != char_is_rtl(runs, c);
    if leading { (c, false) } else { (c + 1, true) }
}

pub(super) struct Paragraph<'t> {
    info: BidiInfo<'t>,
    char_bytes: Vec<usize>,
}

impl<'t> Paragraph<'t> {
    pub(super) fn of(text: &'t str, rtl: bool) -> Paragraph<'t> {
        let level = if rtl { Level::rtl() } else { Level::ltr() };
        Paragraph {
            info: BidiInfo::new(text, Some(level)),
            char_bytes: text
                .char_indices()
                .map(|(b, _)| b)
                .chain([text.len()])
                .collect(),
        }
    }

    fn char_at(&self, byte: usize) -> usize {
        self.char_bytes.partition_point(|&b| b < byte)
    }

    pub(super) fn levels(&self) -> &[Level] {
        &self.info.levels
    }

    pub(super) fn runs(&self, bytes: Range<usize>) -> Vec<(Range<usize>, bool)> {
        if bytes.is_empty() {
            return Vec::new();
        }
        let Some(para) = self
            .info
            .paragraphs
            .iter()
            .find(|para| para.range.contains(&bytes.start))
        else {
            return Vec::new();
        };
        let line = bytes.start..bytes.end.min(para.range.end);
        let (levels, runs) = self.info.visual_runs(para, line);
        runs.into_iter()
            .filter(|run| !run.is_empty())
            .map(|run| {
                let rtl = levels.get(run.start).is_some_and(|level| level.is_rtl());
                (self.char_at(run.start)..self.char_at(run.end), rtl)
            })
            .collect()
    }
}

pub(super) struct Row<'a> {
    pub(super) room: f32,
    pub(super) indent: f32,
    pub(super) hyphen: Option<f32>,
    pub(super) spaces: &'a [usize],
}

pub(super) struct Arranged {
    pub(super) runs: Vec<Run>,
    pub(super) paint: Vec<(PaintLine, f32)>,
    pub(super) fonts: Vec<crate::view::shaper::FontFace>,
}

pub(super) fn arrange(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    paragraph: &Paragraph<'_>,
    (frag, row): (&mut LineFragment, Row<'_>),
    (rtl, hyphen_character): (bool, char),
) -> Arranged {
    let (cs, ce) = (frag.char_range.start, frag.char_range.end);
    let logical = frag.xs.clone();
    let x = |c: usize| logical.get(c - cs).copied().unwrap_or(0.0);
    let start = frag.xs.first().copied().unwrap_or(0.0);
    let end = frag.xs.last().copied().unwrap_or(start);
    let hyphen = row.hyphen.unwrap_or(0.0);
    let ordered = paragraph.runs(frag.byte_range.clone());
    let mut offsets = Vec::with_capacity(ordered.len());
    let mut along = 0.0;
    for (chars, run_rtl) in &ordered {
        let width = x(chars.end) - x(chars.start);
        let ends_row = chars.contains(&(ce.saturating_sub(1))) && ce > cs;
        let extra = if ends_row { hyphen } else { 0.0 };
        offsets.push(along + if *run_rtl { extra } else { 0.0 });
        along += width + extra;
    }
    let left = if rtl {
        row.room - end - hyphen - row.indent
    } else {
        start
    };
    if rtl {
        for value in &mut frag.xs {
            *value = *value - start + left;
        }
    }
    let runs: Vec<Run> = ordered
        .iter()
        .zip(&offsets)
        .map(|((chars, run_rtl), offset)| Run {
            chars: chars.clone(),
            rtl: *run_rtl,
            offset: *offset,
        })
        .collect();
    let mut arranged = Arranged {
        runs: Vec::new(),
        paint: Vec::new(),
        fonts: Vec::new(),
    };
    for run in &runs {
        let mut cuts = vec![run.chars.start];
        cuts.extend(
            row.spaces
                .iter()
                .map(|&space| cs + space + 1)
                .filter(|&cut| cut > run.chars.start && cut < run.chars.end),
        );
        cuts.push(run.chars.end);
        for pair in cuts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let bytes = paragraph.char_bytes[a]..paragraph.char_bytes[b];
            if bytes.is_empty() {
                continue;
            }
            let piece = Piece::of(request, bytes.clone());
            let direction = if run.rtl {
                TextDirection::Rtl
            } else {
                TextDirection::Ltr
            };
            let ask = ShapeRequest {
                direction,
                wrap_width: f32::MAX,
                ..piece.request(request)
            };
            let alone = match row.hyphen {
                Some(_) if b == ce => with_hyphen(shaper, &ask, hyphen_character),
                _ => shaper.shape(&ask),
            };
            let run_x = left + run.offset;
            let geometric_left = |c: usize| {
                if run.rtl {
                    run_x + x(run.chars.end) - x(c + 1)
                } else {
                    run_x + x(c) - x(run.chars.start)
                }
            };
            let piece_left =
                match first_cluster(&alone.paint, &paragraph.char_bytes[a..=b], bytes.start) {
                    Some((glyph_x, first, last)) => {
                        geometric_left(if run.rtl { a + last } else { a + first }) - glyph_x
                    }
                    None if run.rtl => {
                        let width = alone.fragments.first().map_or(0.0, LineFragment::width);
                        run_x + x(run.chars.end) - x(a) - width
                    }
                    None => geometric_left(a),
                };
            arranged.fonts.extend(alone.fonts);
            for mut line in alone.paint {
                line.row = frag.row;
                line.rows = 1;
                line.start_byte += bytes.start;
                arranged.paint.push((line, piece_left));
            }
        }
    }
    arranged.paint.sort_by_key(|(line, _)| line.start_byte);
    let identity = runs.iter().all(|run| !run.rtl)
        && runs
            .windows(2)
            .all(|pair| pair[0].chars.end == pair[1].chars.start);
    if !identity {
        arranged.runs = runs;
    }
    arranged
}

fn first_cluster(
    paint: &[PaintLine],
    char_bytes: &[usize],
    base: usize,
) -> Option<(f32, usize, usize)> {
    let chars = char_bytes.len().saturating_sub(1);
    let mut glyphs: Vec<(usize, f32)> = Vec::new();
    for line in paint {
        let data = line.line.data();
        for run in 0..data.runs() {
            for glyph in 0..data.run_len(run) {
                if let Some(glyph) = data.glyph(GlyphIndex { run, glyph })
                    && glyph.x.is_finite()
                {
                    glyphs.push((line.start_byte + glyph.byte_index, glyph.x));
                }
            }
        }
    }
    let char_of = |byte: usize| {
        char_bytes
            .partition_point(|&b| b - base <= byte)
            .saturating_sub(1)
    };
    let &(first_byte, glyph_x) = glyphs
        .iter()
        .filter(|(byte, _)| char_of(*byte) < chars)
        .min_by_key(|(byte, _)| *byte)?;
    let first = char_of(first_byte);
    let next = glyphs
        .iter()
        .map(|(byte, _)| char_of(*byte))
        .filter(|&c| c > first && c < chars)
        .min()
        .unwrap_or(chars);
    Some((glyph_x, first, next.saturating_sub(1).max(first)))
}

pub(super) fn real_rows(
    rows: Vec<Vec<Run>>,
    fragments: &[LineFragment],
    sub_of_real: &[usize],
) -> Vec<Vec<Run>> {
    let real_of = |sub: usize| -> usize {
        let i = sub_of_real.partition_point(|&x| x < sub);
        if sub_of_real.get(i) == Some(&sub) {
            i
        } else {
            i.saturating_sub(1)
        }
    };
    rows.into_iter()
        .map(|runs| {
            runs.into_iter()
                .map(|run| Run {
                    chars: real_of(run.chars.start)..real_of(run.chars.end),
                    ..run
                })
                .collect()
        })
        .collect::<Vec<_>>()
        .into_iter()
        .enumerate()
        .map(|(row, runs)| match fragments.get(row) {
            Some(frag) => retiled(runs, frag),
            None => runs,
        })
        .collect()
}

pub(super) fn retile(rows: &mut [Vec<Run>], fragments: &[LineFragment]) {
    for (row, runs) in rows.iter_mut().enumerate() {
        if let Some(frag) = fragments.get(row) {
            *runs = retiled(std::mem::take(runs), frag);
        }
    }
}

fn retiled(mut runs: Vec<Run>, frag: &LineFragment) -> Vec<Run> {
    if runs.is_empty() {
        return runs;
    }
    let (s, e) = (frag.char_range.start, frag.char_range.end);
    let mut logical: Vec<usize> = (0..runs.len()).collect();
    logical.sort_by_key(|&i| (runs[i].chars.start, runs[i].chars.end));
    let mut at = s;
    for (k, &i) in logical.iter().enumerate() {
        let end = if k + 1 == logical.len() {
            e
        } else {
            runs[i].chars.end.clamp(at, e)
        };
        runs[i].chars = at..end;
        at = end;
    }
    runs.retain(|run| !run.chars.is_empty());
    if runs.len() == 1 && !runs[0].rtl {
        runs.clear();
    }
    runs
}

pub(crate) fn visual_text(text: &str, rtl: bool) -> String {
    if !rtl && !has_rtl_text(text) {
        return text.to_owned();
    }
    let paragraph = Paragraph::of(text, rtl);
    paragraph
        .info
        .paragraphs
        .iter()
        .map(|para| paragraph.info.reorder_line(para, para.range.clone()))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cluster {
    start: usize,
    end: usize,
    left: f32,
    right: f32,
    rtl: bool,
}

fn clusters(text: &str, frag: &LineFragment, runs: &[Run]) -> Vec<Cluster> {
    use unicode_segmentation::UnicodeSegmentation;
    let row = text.get(frag.byte_range.clone()).unwrap_or_default();
    let mut starts: Vec<usize> = Vec::new();
    let mut chars = frag.char_range.start;
    for grapheme in row.graphemes(true) {
        starts.push(chars);
        chars += grapheme.chars().count();
    }
    starts.push(frag.char_range.end);
    let mut out: Vec<Cluster> = starts
        .windows(2)
        .filter(|pair| pair[0] < pair[1])
        .map(|pair| {
            let (start, end) = (pair[0], pair[1]);
            let (mut left, mut right) = (f32::MAX, f32::MIN);
            for c in start..end {
                let (l, r) = char_edges(frag, runs, c);
                left = left.min(l);
                right = right.max(r);
            }
            Cluster {
                start,
                end,
                left,
                right,
                rtl: char_is_rtl(runs, start),
            }
        })
        .filter(|cluster| cluster.right - cluster.left > TOUCHING)
        .collect();
    out.sort_by(|a, b| a.left.total_cmp(&b.left));
    out
}

fn landing(cluster: &Cluster, right: bool) -> (usize, bool) {
    match (right, cluster.rtl) {
        (true, false) | (false, true) => (cluster.end, true),
        (true, true) | (false, false) => (cluster.start, false),
    }
}

pub(crate) enum Step {
    To(usize, usize, bool),
    Leave,
}

pub(crate) fn visual_step(
    text: &str,
    (fragments, visual): (&[LineFragment], &Visual),
    (row, offset, upstream): (usize, usize, bool),
    right: bool,
) -> Step {
    let Some(frag) = fragments.get(row) else {
        return Step::Leave;
    };
    let runs = visual.row(row);
    let order = clusters(text, frag, runs);
    let x = caret_x(frag, runs, offset, upstream);
    let (fs, fe) = (frag.char_range.start, frag.char_range.end);
    let attached = if offset > fs && (upstream || offset == fe) {
        offset - 1
    } else {
        offset
    };
    let at = order
        .iter()
        .position(|c| (c.start..c.end).contains(&attached));
    let crossed = match at {
        Some(k) => {
            let cluster = order[k];
            let on_right = (x - cluster.right).abs() <= (x - cluster.left).abs();
            match (right, on_right) {
                (true, true) => order.get(k + 1),
                (false, false) => k.checked_sub(1).and_then(|k| order.get(k)),
                _ => Some(&order[k]),
            }
        }
        None if right => order.iter().find(|c| c.left >= x - TOUCHING),
        None => order.iter().rev().find(|c| c.right <= x + TOUCHING),
    };
    match crossed {
        Some(cluster) => {
            let (offset, upstream) = landing(cluster, right);
            Step::To(row, offset, upstream)
        }
        None => {
            let next = match (right, visual.rtl) {
                (true, false) | (false, true) => row.checked_add(1),
                (true, true) | (false, false) => row.checked_sub(1),
            };
            let Some(next) = next.filter(|&r| r < fragments.len()) else {
                return Step::Leave;
            };
            let (offset, upstream) = enter_row(text, &fragments[next], visual.row(next), right);
            Step::To(next, offset, upstream)
        }
    }
}

pub(crate) fn enter_row(
    text: &str,
    frag: &LineFragment,
    runs: &[Run],
    right: bool,
) -> (usize, bool) {
    let order = clusters(text, frag, runs);
    let edge = if right { order.first() } else { order.last() };
    edge.map_or((frag.char_range.start, false), |cluster| {
        landing(cluster, !right)
    })
}

pub(crate) fn rtl_chars(
    text: &str,
    rtl: bool,
    bytes: Range<usize>,
    chars: Range<usize>,
) -> Vec<bool> {
    let mut out = vec![false; chars.len()];
    for (run, run_rtl) in Paragraph::of(text, rtl).runs(bytes) {
        if run_rtl {
            for c in run {
                if let Some(slot) = c.checked_sub(chars.start).and_then(|i| out.get_mut(i)) {
                    *slot = true;
                }
            }
        }
    }
    out
}
