use std::ops::Range;

use crate::view::shaper::{LineFragment, ShapeRequest, Shaper, breaking_space};
use crate::view::typography::{TextWrap, Typography};

use super::hyphenated::{Hyphenating, Lines, greedy_line};
use super::{Indent, Piece, append_shaped};

pub(super) const STEPS: usize = 12;
pub(super) const PRETTY_ROWS: usize = 4;
const TOLERANCE: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Wrapping {
    style: TextWrap,
    row_limit: usize,
    last_row: f32,
}

impl Wrapping {
    pub(super) const AUTO: Wrapping = Wrapping {
        style: TextWrap::Auto,
        row_limit: 0,
        last_row: 0.0,
    };

    pub(super) fn of(style: TextWrap, typography: &Typography) -> Wrapping {
        let last_row = typography.pretty_last_row;
        Wrapping {
            style,
            row_limit: typography.balance_row_limit,
            last_row: if last_row.is_nan() {
                0.0
            } else {
                last_row.clamp(0.0, 1.0)
            },
        }
    }

    pub(super) fn is_auto(self) -> bool {
        match self.style {
            TextWrap::Auto => true,
            TextWrap::Balance => self.row_limit < 2,
            TextWrap::Pretty => self.last_row <= 0.0,
        }
    }
}

pub(super) fn wrap_piece(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    indent: Indent,
    wrapping: Wrapping,
    hyphenating: Hyphenating<'_>,
) -> Lines {
    let text = request.text;
    let mut lines: Vec<Range<usize>> = Vec::new();
    let mut start = 0;
    for (at, _) in text.match_indices('\n') {
        lines.push(start..at);
        start = at + 1;
    }
    lines.push(start..text.len());
    let pieces: Vec<Piece<'_>> = lines
        .iter()
        .map(|line| Piece::of(request, line.clone()))
        .collect();
    let indent_of = |i: usize| {
        if i == 0 { indent } else { indent.after_first() }
    };
    let greedy: Vec<Lines> = pieces
        .iter()
        .zip(&lines)
        .enumerate()
        .map(|(i, (piece, line))| {
            greedy_line(
                shaper,
                &piece.request(request),
                indent_of(i),
                hyphenating.within(line.start),
            )
        })
        .collect();
    let rows: usize = greedy.iter().map(|lines| lines.shaped.rows()).sum();
    let balances = wrapping.style == TextWrap::Balance && rows <= wrapping.row_limit;
    let mut out = Lines::default();
    let count = lines.len();
    for (i, ((line, piece), greedy)) in lines.iter().zip(&pieces).zip(greedy).enumerate() {
        let line_request = piece.request(request);
        let hyphenating = hyphenating.within(line.start);
        let shaped = if balances {
            balanced(shaper, &line_request, indent_of(i), greedy, hyphenating)
        } else if wrapping.style == TextWrap::Pretty {
            pretty(
                shaper,
                &line_request,
                (indent_of(i), hyphenating),
                greedy,
                wrapping.last_row,
            )
        } else {
            greedy
        };
        let chars = text[..line.start].chars().count();
        out.append(shaped, (line.start, chars));
        if i + 1 < count
            && let Some(last) = out.shaped.fragments.last_mut()
        {
            last.hard_break = true;
        }
    }
    out
}

fn balanced(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    indent: Indent,
    greedy: Lines,
    hyphenating: Hyphenating<'_>,
) -> Lines {
    let rows = greedy.rows();
    if rows < 2 {
        return greedy;
    }
    let mut lo = lower_bound(&greedy.shaped.fragments, request, indent);
    let mut hi = request.wrap_width;
    let openings = hyphenating.openings(request.text);
    let cuts = |lines: &Lines| cuts(lines, request.text, &openings);
    let cut = cuts(&greedy);
    let mut best = greedy;
    for _ in 0..STEPS {
        if hi - lo <= TOLERANCE {
            break;
        }
        let mid = (lo + hi) / 2.0;
        let shaped = greedy_line(
            shaper,
            &ShapeRequest {
                wrap_width: mid,
                ..*request
            },
            indent,
            hyphenating,
        );
        if shaped.rows() == rows && cuts(&shaped) <= cut {
            hi = mid;
            best = shaped;
        } else {
            lo = mid;
        }
    }
    best
}

fn pretty(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    (indent, hyphenating): (Indent, Hyphenating<'_>),
    greedy: Lines,
    last_row: f32,
) -> Lines {
    let text = request.text;
    let rows = greedy.rows();
    let least = last_row * (request.wrap_width - indent.rest);
    let had = greedy
        .shaped
        .fragments
        .last()
        .map_or(0.0, |last| ink(last, text));
    if rows < 2 || had >= least {
        return greedy;
    }
    let room = |row: usize| request.wrap_width - if row == 0 { indent.first } else { indent.rest };
    let openings = hyphenating.openings(text);
    let mut longest: Option<(f32, usize, Vec<usize>)> = None;
    for tail in 2..=rows.min(PRETTY_ROWS) {
        let first = rows - tail;
        if first > 0 && greedy.hyphen_after(first - 1).is_some() {
            continue;
        }
        let frags = &greedy.shaped.fragments[first..];
        let Some((breaks, wide)) = rebreak(frags, (request, &openings), |j| room(first + j), least)
        else {
            continue;
        };
        let mut starts = vec![frags[0].byte_range.start];
        starts.extend(breaks);
        if wide >= least {
            longest = Some((wide, first, starts));
            break;
        }
        if wide > had + 0.01
            && longest
                .as_ref()
                .is_none_or(|(kept, ..)| wide > *kept + 0.01)
        {
            longest = Some((wide, first, starts));
        }
    }
    let Some((_, first, starts)) = longest else {
        return greedy;
    };
    reshaped(
        shaper,
        request,
        (indent, hyphenating),
        (first, &starts),
        |j| room(first + j),
    )
    .unwrap_or(greedy)
}

struct Letter {
    byte: usize,
    blank: bool,
    from: f32,
    to: f32,
}

fn letters(frags: &[LineFragment], text: &str) -> Vec<Letter> {
    let mut out = Vec::new();
    let mut along = 0.0;
    for frag in frags {
        let x = |i: usize| frag.xs.get(i).copied().unwrap_or(0.0);
        for (i, (at, ch)) in text[frag.byte_range.clone()].char_indices().enumerate() {
            out.push(Letter {
                byte: frag.byte_range.start + at,
                blank: breaking_space(ch),
                from: along + x(i) - x(0),
                to: along + x(i + 1) - x(0),
            });
        }
        along += frag.xs.last().copied().unwrap_or(0.0) - x(0);
    }
    out
}

fn rebreak(
    frags: &[LineFragment],
    (request, openings): (&ShapeRequest<'_>, &[usize]),
    room: impl Fn(usize) -> f32,
    least: f32,
) -> Option<(Vec<usize>, f32)> {
    const FITS: f32 = 0.01;
    let rows = frags.len();
    let emptiest = widest_gap(frags, request.text);
    let letters = letters(frags, request.text);
    let mut points = vec![0];
    points.extend((1..letters.len()).filter(|&i| {
        let opens = letters[i - 1].blank && !letters[i].blank;
        opens && !crate::view::shaper::splits_no_break(letters[i].byte, request.no_break)
            || openings.binary_search(&letters[i].byte).is_ok()
    }));
    points.push(letters.len());
    let ink = |a: usize, b: usize| {
        letters[a..b]
            .iter()
            .rposition(|letter| !letter.blank)
            .map_or(0.0, |last| letters[a + last].to - letters[a].from)
    };
    let end = points.len() - 1;
    let mut best: Vec<Vec<Option<(f32, usize)>>> = vec![vec![None; points.len()]; rows];
    for p in 1..end {
        let wide = ink(0, points[p]);
        if wide <= room(0) + FITS && room(0) - wide <= emptiest + FITS {
            best[0][p] = Some(((room(0) - wide).powi(2), 0));
        }
    }
    for row in 1..rows - 1 {
        for p in 1..end {
            for q in 1..p {
                let Some((cost, _)) = best[row - 1][q] else {
                    continue;
                };
                let wide = ink(points[q], points[p]);
                if wide > room(row) + FITS || room(row) - wide > emptiest + FITS {
                    continue;
                }
                let cost = cost + (room(row) - wide).powi(2);
                if best[row][p].is_none_or(|(kept, _)| cost < kept) {
                    best[row][p] = Some((cost, q));
                }
            }
        }
    }
    let last = rows - 1;
    let ends: Vec<(f32, f32, usize)> = (1..end)
        .filter_map(|q| {
            let (cost, _) = best[last - 1][q]?;
            let wide = ink(points[q], points[end]);
            (wide <= room(last) + FITS).then_some((wide.min(least), cost, q))
        })
        .collect();
    let (wide, _, mut at) = ends
        .into_iter()
        .min_by(|a, b| b.0.total_cmp(&a.0).then(a.1.total_cmp(&b.1)))?;
    let mut starts = vec![0; rows - 1];
    for row in (0..last).rev() {
        starts[row] = letters[points[at]].byte;
        at = best[row][at].map_or(0, |(_, q)| q);
    }
    Some((starts, wide))
}

fn reshaped(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    (indent, hyphenating): (Indent, Hyphenating<'_>),
    (first, starts): (usize, &[usize]),
    room: impl Fn(usize) -> f32,
) -> Option<Lines> {
    const FITS: f32 = 0.5;
    let text = request.text;
    let mut out = if first == 0 {
        Lines::default()
    } else {
        let head = Piece::of(request, 0..starts[0]);
        let head = greedy_line(shaper, &head.request(request), indent, hyphenating);
        if head.rows() != first {
            return None;
        }
        head
    };
    for (j, &start) in starts.iter().enumerate() {
        let end = starts.get(j + 1).copied().unwrap_or(text.len());
        let piece = Piece::of(request, start..end);
        let row = shaper.shape(&ShapeRequest {
            wrap_width: f32::MAX,
            ..piece.request(request)
        });
        let fits = row.fragments.len() == 1 && ink(&row.fragments[0], piece.text) <= room(j) + FITS;
        if !fits {
            return None;
        }
        append_shaped(&mut out.shaped, row, (start, text[..start].chars().count()));
    }
    Some(out)
}

fn cuts(lines: &Lines, text: &str, openings: &[usize]) -> usize {
    let frags = &lines.shaped.fragments;
    frags
        .iter()
        .enumerate()
        .take(frags.len().saturating_sub(1))
        .filter(|(k, frag)| {
            !frag.hard_break
                && lines.hyphen_after(*k).is_none()
                && openings.binary_search(&frag.byte_range.end).is_err()
                && splits_a_word(text, frag.byte_range.end)
        })
        .count()
}

fn splits_a_word(text: &str, at: usize) -> bool {
    let (Some(before), Some(after)) = (
        text.get(..at).and_then(|head| head.chars().next_back()),
        text.get(at..).and_then(|tail| tail.chars().next()),
    ) else {
        return false;
    };
    !before.is_whitespace() && !breaks_after(before) && !ideographic(before) && !ideographic(after)
}

fn breaks_after(c: char) -> bool {
    matches!(c, '-' | '/' | '\u{AD}' | '\u{2010}'..='\u{2015}')
}

fn ideographic(c: char) -> bool {
    matches!(
        c,
        '\u{2E80}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}' | '\u{20000}'..='\u{3FFFF}'
    )
}

fn lower_bound(frags: &[LineFragment], request: &ShapeRequest<'_>, indent: Indent) -> f32 {
    let total: f32 = frags
        .iter()
        .enumerate()
        .map(|(k, frag)| ink(frag, request.text) + if k == 0 { indent.first } else { indent.rest })
        .sum();
    (total / frags.len().max(1) as f32 - 2.0 * request.font_size).max(1.0)
}

fn ink(frag: &LineFragment, text: &str) -> f32 {
    let row = &text[frag.byte_range.clone()];
    let end = row
        .chars()
        .enumerate()
        .filter(|(_, c)| !breaking_space(*c))
        .last()
        .map_or(0, |(i, _)| i + 1);
    let start = frag.xs.first().copied().unwrap_or(0.0);
    frag.xs.get(end).copied().unwrap_or(start) - start
}

fn widest_gap(frags: &[LineFragment], text: &str) -> f32 {
    let (mut word, mut space) = (0.0f32, 0.0f32);
    for frag in frags {
        let chars: Vec<char> = text[frag.byte_range.clone()].chars().collect();
        let x = |i: usize| frag.xs.get(i).copied().unwrap_or(0.0);
        let mut from = None;
        for (i, c) in chars.iter().enumerate() {
            if breaking_space(*c) {
                space = space.max(x(i + 1) - x(i));
                if let Some(from) = from.take() {
                    word = word.max(x(i) - x(from));
                }
            } else if from.is_none() {
                from = Some(i);
            }
        }
        if let Some(from) = from {
            word = word.max(x(chars.len()) - x(from));
        }
    }
    word + 2.0 * space
}
