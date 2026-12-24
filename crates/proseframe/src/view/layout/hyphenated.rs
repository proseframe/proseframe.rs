use std::cell::Cell;

use crate::view::shaper::{ShapeRequest, ShapedText, Shaper, StyledRun, breaking_space};
use crate::view::typography::{Hyphenation, Hyphens};

use super::hung::Ends;
use super::{Indent, Piece, append_shaped, shape_line};

pub(super) const SOFT_HYPHEN: char = '\u{AD}';
const FITS: f32 = 0.01;
const SHAPED_FITS: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct HyphenEnd {
    pub(super) row: usize,
    pub(super) width: f32,
}

#[derive(Debug, Default)]
pub(super) struct Lines {
    pub(super) shaped: ShapedText,
    pub(super) hyphens: Vec<HyphenEnd>,
}

impl Lines {
    pub(super) fn of(shaped: ShapedText) -> Lines {
        Lines {
            shaped,
            hyphens: Vec::new(),
        }
    }

    pub(super) fn rows(&self) -> usize {
        self.shaped.fragments.len()
    }

    pub(super) fn append(&mut self, lines: Lines, (b0, c0): (usize, usize)) {
        let row0 = self.shaped.fragments.len();
        self.hyphens
            .extend(lines.hyphens.into_iter().map(|end| HyphenEnd {
                row: end.row + row0,
                ..end
            }));
        append_shaped(&mut self.shaped, lines.shaped, (b0, c0));
    }

    pub(super) fn hyphen_after(&self, row: usize) -> Option<f32> {
        self.hyphens
            .iter()
            .find(|end| end.row == row)
            .map(|end| end.width)
    }
}

#[cfg(feature = "hyphenation")]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Dictionary(hypher::Lang);

#[cfg(not(feature = "hyphenation"))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dictionary {}

impl Dictionary {
    #[cfg(feature = "hyphenation")]
    fn of(tag: &str) -> Option<Dictionary> {
        let primary = tag.split(['-', '_']).next()?.as_bytes();
        let [a, b] = primary else {
            return None;
        };
        hypher::Lang::from_iso([a.to_ascii_lowercase(), b.to_ascii_lowercase()]).map(Dictionary)
    }

    #[cfg(not(feature = "hyphenation"))]
    fn of(_tag: &str) -> Option<Dictionary> {
        None
    }

    #[cfg(feature = "hyphenation")]
    fn breaks(self, word: &str, before: usize, after: usize, out: &mut Vec<usize>, at: usize) {
        let mut syllables = hypher::hyphenate_bounded(word, self.0, before, after).peekable();
        let mut end = at;
        while let Some(syllable) = syllables.next() {
            end += syllable.len();
            if syllables.peek().is_some() {
                out.push(end);
            }
        }
    }

    #[cfg(not(feature = "hyphenation"))]
    fn breaks(self, _word: &str, _before: usize, _after: usize, _out: &mut Vec<usize>, _at: usize) {
        match self {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hyphenating<'a> {
    style: Hyphenation,
    dictionary: Option<Dictionary>,
    soft: &'a [usize],
    glued: &'a [std::ops::Range<usize>],
    openings: &'a [usize],
    base: usize,
    ends: Ends<'a>,
}

impl<'a> Hyphenating<'a> {
    pub(super) const OFF: Hyphenating<'static> = Hyphenating {
        style: Hyphenation {
            mode: Hyphens::None,
            character: '-',
            min_word: 0,
            min_before: 0,
            min_after: 0,
            max_consecutive: None,
        },
        dictionary: None,
        soft: &[],
        glued: &[],
        openings: &[],
        base: 0,
        ends: Ends::OFF,
    };

    pub(super) fn of(style: Hyphenation, language: &str) -> Hyphenating<'static> {
        let dictionary = if style.mode == Hyphens::Auto {
            Dictionary::of(language)
        } else {
            None
        };
        Hyphenating {
            style,
            dictionary,
            soft: &[],
            glued: &[],
            openings: &[],
            base: 0,
            ends: Ends::OFF,
        }
    }

    pub(super) fn character(&self) -> char {
        self.style.character
    }

    pub(super) fn with_soft<'b>(
        self,
        soft: &'b [usize],
        glued: &'b [std::ops::Range<usize>],
        openings: &'b [usize],
    ) -> Hyphenating<'b>
    where
        'a: 'b,
    {
        Hyphenating {
            style: self.style,
            dictionary: self.dictionary,
            soft,
            glued,
            openings,
            base: self.base,
            ends: self.ends,
        }
    }

    pub(super) fn with_ends<'b>(self, ends: Ends<'b>) -> Hyphenating<'b>
    where
        'a: 'b,
    {
        Hyphenating {
            style: self.style,
            dictionary: self.dictionary,
            soft: self.soft,
            glued: self.glued,
            openings: self.openings,
            base: self.base,
            ends,
        }
    }

    pub(super) fn ends(&self) -> Ends<'a> {
        self.ends
    }

    pub(super) fn within(self, at: usize) -> Self {
        Hyphenating {
            base: self.base + at,
            ..self
        }
    }

    pub(super) fn is_off(&self) -> bool {
        !self.hyphenates() && self.openings.is_empty() && self.ends.is_off()
    }

    fn hyphenates(&self) -> bool {
        match self.style.mode {
            Hyphens::None => false,
            Hyphens::Manual => !self.soft.is_empty(),
            Hyphens::Auto => !self.soft.is_empty() || self.dictionary.is_some(),
        }
    }

    pub(super) fn openings(&self, line: &str) -> Vec<usize> {
        self.openings
            .iter()
            .filter(|&&at| at > self.base && at < self.base + line.len())
            .map(|&at| at - self.base)
            .collect()
    }

    fn points(&self, line: &str) -> Vec<usize> {
        if !self.hyphenates() {
            return Vec::new();
        }
        let soft: Vec<usize> = self
            .soft
            .iter()
            .filter(|&&at| at > self.base && at < self.base + line.len())
            .map(|&at| at - self.base)
            .collect();
        let mut out = soft.clone();
        if let Some(dictionary) = self.dictionary {
            for (start, word) in words(line) {
                let end = start + word.len();
                if soft.iter().any(|&at| at > start && at < end) {
                    continue;
                }
                for (at, letters) in letter_runs(word) {
                    if letters.chars().count() < self.style.min_word.max(2) {
                        continue;
                    }
                    dictionary.breaks(
                        letters,
                        self.style.min_before.max(1),
                        self.style.min_after.max(1),
                        &mut out,
                        start + at,
                    );
                }
            }
        }
        let base = self.base;
        out.retain(|&at| {
            !self
                .glued
                .iter()
                .any(|glue| glue.start < base + at && base + at < glue.end)
                && line
                    .get(..at)
                    .and_then(|head| head.chars().next_back())
                    .is_some_and(|c| !c.is_whitespace())
                && line
                    .get(at..)
                    .and_then(|tail| tail.chars().next())
                    .is_some_and(|c| !c.is_whitespace())
        });
        out.sort_unstable();
        out.dedup();
        out
    }
}

fn words(line: &str) -> impl Iterator<Item = (usize, &str)> {
    line.split(char::is_whitespace)
        .filter(|word| !word.is_empty())
        .map(move |word| (word.as_ptr() as usize - line.as_ptr() as usize, word))
}

fn letter_runs(word: &str) -> impl Iterator<Item = (usize, &str)> {
    word.split(|c: char| !c.is_alphabetic())
        .filter(|run| !run.is_empty())
        .map(move |run| (run.as_ptr() as usize - word.as_ptr() as usize, run))
}

pub(super) fn with_hyphen(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    character: char,
) -> ShapedText {
    let mut text = String::with_capacity(request.text.len() + character.len_utf8());
    text.push_str(request.text);
    text.push(character);
    let mut runs: Vec<StyledRun> = request.runs.to_vec();
    match runs.iter_mut().rev().find(|run| run.len > 0) {
        Some(last) => last.len += character.len_utf8(),
        None => runs.push(StyledRun::plain(character.len_utf8())),
    }
    shaper.shape(&ShapeRequest {
        text: &text,
        runs: &runs,
        wrap_width: f32::MAX,
        ..*request
    })
}

fn hyphened(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    character: char,
) -> Option<(ShapedText, f32)> {
    let mut shaped = with_hyphen(shaper, request, character);
    let chars = request.text.chars().count();
    let [frag] = shaped.fragments.as_mut_slice() else {
        return None;
    };
    if frag.xs.len() != chars + 2 {
        return None;
    }
    let width = frag.xs[chars + 1] - frag.xs[chars];
    frag.xs.truncate(chars + 1);
    frag.byte_range = 0..request.text.len();
    frag.char_range = 0..chars;
    for line in &mut shaped.paint {
        line.rows = 1;
    }
    Some((shaped, width))
}

struct Choice {
    row: usize,
    at: usize,
    hyphen: bool,
}

pub(super) fn greedy_line(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    indent: Indent,
    hyphenating: Hyphenating<'_>,
) -> Lines {
    let points = hyphenating.points(request.text);
    let openings = hyphenating.openings(request.text);
    let mut shaped = shape_line(shaper, request, indent);
    if points.is_empty() && openings.is_empty() && hyphenating.ends.is_off() {
        return Lines::of(shaped);
    }
    let text = request.text;
    let character = hyphenating.style.character;
    let estimate = Cell::new(None);
    let hyphen_width = |at: usize| {
        if let Some(width) = estimate.get() {
            return width;
        }
        let run = run_at(request.runs, at.saturating_sub(1));
        let mut buf = [0u8; 4];
        let width = shaper.measure_run_text(
            character.encode_utf8(&mut buf),
            request.font_size,
            &run,
            request.bold,
            request.mono,
        );
        estimate.set(Some(width));
        width
    };
    let chars_to = |byte: usize| text[..byte].chars().count();
    let mut out = Lines::default();
    let mut start = 0;
    let mut now = indent;
    let mut in_a_row = 0;
    let allowed = |row: usize, in_a_row: usize| {
        let after = if row == 0 { in_a_row + 1 } else { 1 };
        hyphenating
            .style
            .max_consecutive
            .is_none_or(|most| after <= usize::from(most))
    };
    loop {
        let room = |row: usize| request.wrap_width - if row == 0 { now.first } else { now.rest };
        let choice = (0..shaped.fragments.len().saturating_sub(1)).find_map(|row| {
            if let Some(pulled) = pull(&shaped, row, (request, start), hyphenating, room(row)) {
                return Some(pulled);
            }
            let points = if allowed(row, in_a_row) {
                &points[..]
            } else {
                &[]
            };
            choose(
                &shaped,
                row,
                (text, start),
                (points, &openings),
                room(row),
                &hyphen_width,
            )
        });
        let Some(Choice { row, at, hyphen }) = choice else {
            out.append(Lines::of(shaped), (start, chars_to(start)));
            break;
        };
        let row_start = start + shaped.fragments[row].byte_range.start;
        let Some(head) = rows_above(shaper, request, (&shaped, row), start, now) else {
            out.append(Lines::of(shaped), (start, chars_to(start)));
            break;
        };
        let piece = Piece::of(request, row_start..at);
        if !hyphen {
            let alone = shaper.shape(&ShapeRequest {
                wrap_width: f32::MAX,
                ..piece.request(request)
            });
            if alone.fragments.len() != 1 {
                out.append(Lines::of(shaped), (start, chars_to(start)));
                break;
            }
            for (rows, from) in head {
                out.append(Lines::of(rows), (from, chars_to(from)));
            }
            out.append(Lines::of(alone), (row_start, chars_to(row_start)));
            in_a_row = 0;
            start = at;
            now = indent.after_first();
            if at >= text.len() {
                break;
            }
            let rest = Piece::of(request, at..text.len());
            shaped = shape_line(shaper, &rest.request(request), now);
            continue;
        }
        let fitted =
            hyphened(shaper, &piece.request(request), character).filter(|(alone, width)| {
                let frag = &alone.fragments[0];
                let ink = frag.xs.last().copied().unwrap_or(0.0) - frag.xs[0];
                ink + width <= room(row) + SHAPED_FITS
            });
        let Some((alone, width)) = fitted else {
            out.append(Lines::of(shaped), (start, chars_to(start)));
            break;
        };
        for (rows, from) in head {
            out.append(Lines::of(rows), (from, chars_to(from)));
        }
        let hyphen_row = out.rows();
        out.append(Lines::of(alone), (row_start, chars_to(row_start)));
        out.hyphens.push(HyphenEnd {
            row: hyphen_row,
            width,
        });
        in_a_row = if row == 0 { in_a_row + 1 } else { 1 };
        start = at;
        now = indent.after_first();
        let rest = Piece::of(request, at..text.len());
        shaped = shape_line(shaper, &rest.request(request), now);
    }
    out
}

fn rows_above(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    (shaped, row): (&ShapedText, usize),
    start: usize,
    indent: Indent,
) -> Option<Vec<(ShapedText, usize)>> {
    let from = |row: usize| start + shaped.fragments[row].byte_range.start;
    let cuts_a_word = |row: usize| splits_letters(request.text, from(row));
    let word_row = (1..=row).rev().find(|&row| !cuts_a_word(row)).unwrap_or(0);
    let mut out = Vec::new();
    for rows in [0..word_row, word_row..row] {
        if rows.is_empty() {
            continue;
        }
        let indent = if rows.start == 0 {
            indent
        } else {
            indent.after_first()
        };
        let piece = Piece::of(request, from(rows.start)..from(rows.end));
        let set = shape_line(shaper, &piece.request(request), indent);
        if set.fragments.len() != rows.len() {
            return None;
        }
        out.push((set, from(rows.start)));
    }
    Some(out)
}

fn splits_letters(text: &str, at: usize) -> bool {
    let before = text[..at].chars().next_back();
    let after = text[at..].chars().next();
    before.is_some_and(char::is_alphanumeric) && after.is_some_and(char::is_alphanumeric)
}

fn choose(
    shaped: &ShapedText,
    row: usize,
    (text, start): (&str, usize),
    (points, openings): (&[usize], &[usize]),
    room: f32,
    hyphen_width: &dyn Fn(usize) -> f32,
) -> Option<Choice> {
    let frag = &shaped.fragments[row];
    let below = shaped
        .fragments
        .get(row + 1..)
        .filter(|rows| !rows.is_empty())?;
    let row_start = start + frag.byte_range.start;
    let end = start + frag.byte_range.end;
    let after = text[end..].chars().next()?;
    if frag.hard_break {
        return None;
    }
    let word_end = |ends_word: fn(char) -> bool| {
        text[end..]
            .find(ends_word)
            .map_or(text.len(), |at| end + at)
    };
    let hyphened = if after.is_whitespace() {
        0..0
    } else if splits_letters(text, end) {
        row_start + 1..end + 1
    } else {
        end + 1..word_end(char::is_whitespace)
    };
    let opened = if text[..end].ends_with(breaking_space) {
        end + 1..word_end(breaking_space)
    } else {
        row_start + 1..word_end(breaking_space).max(end + 1)
    };
    let x = |frag: &crate::view::shaper::LineFragment, from: usize, at: usize| {
        let i = text[from..at].chars().count();
        frag.xs.get(i).copied().unwrap_or(0.0) - frag.xs[0]
    };
    let full = frag.xs.last().copied().unwrap_or(0.0) - frag.xs[0];
    let fits = |at: usize, hyphen: bool| {
        let wide = if at <= end {
            x(frag, row_start, at)
        } else {
            let past = below
                .iter()
                .take_while(|next| start + next.byte_range.start < at);
            full + past
                .map(|next| {
                    let from = start + next.byte_range.start;
                    x(next, from, at.min(start + next.byte_range.end))
                })
                .sum::<f32>()
        };
        let hyphen = if hyphen { hyphen_width(at) } else { 0.0 };
        wide + hyphen <= room + FITS
    };
    let last = |points: &[usize], reach: std::ops::Range<usize>, hyphen: bool| {
        let at = points
            .iter()
            .rev()
            .find(|&&at| reach.contains(&at) && fits(at, hyphen))?;
        Some(Choice {
            row,
            at: *at,
            hyphen,
        })
    };
    let hyphened = last(points, hyphened, true);
    let opened = last(openings, opened, false);
    [hyphened, opened]
        .into_iter()
        .flatten()
        .max_by_key(|choice| choice.at)
}

fn pull(
    shaped: &ShapedText,
    row: usize,
    (request, start): (&ShapeRequest<'_>, usize),
    hyphenating: Hyphenating<'_>,
    room: f32,
) -> Option<Choice> {
    if hyphenating.ends.is_off() {
        return None;
    }
    let text = request.text;
    let frag = &shaped.fragments[row];
    let next = shaped.fragments.get(row + 1)?;
    if frag.hard_break || next.byte_range.start != frag.byte_range.end {
        return None;
    }
    let end = start + frag.byte_range.end;
    if !text[..end].ends_with(' ') {
        return None;
    }
    let word_end = text[end..]
        .find(char::is_whitespace)
        .map_or(text.len(), |at| end + at);
    if word_end > start + next.byte_range.end
        || text[word_end..].chars().next().is_some_and(|c| c != ' ')
    {
        return None;
    }
    let (last_at, last) = text[end..word_end].char_indices().next_back()?;
    let last_byte = end + last_at;
    if !hyphenating
        .ends
        .may_hang(last, hyphenating.base + last_byte)
    {
        return None;
    }
    let x = |frag: &crate::view::shaper::LineFragment, i: usize| {
        frag.xs.get(i).copied().unwrap_or(0.0) - frag.xs.first().copied().unwrap_or(0.0)
    };
    let full = x(frag, frag.char_range.len());
    let word = x(next, text[end..last_byte].chars().count());
    if full + word > room + FITS {
        return None;
    }
    let at = text.len() - text[word_end..].trim_start_matches(' ').len();
    if crate::view::shaper::splits_no_break(at, request.no_break) {
        return None;
    }
    Some(Choice {
        row,
        at,
        hyphen: false,
    })
}

fn run_at(runs: &[StyledRun], byte: usize) -> StyledRun {
    let mut at = 0;
    for run in runs {
        if byte < at + run.len {
            return *run;
        }
        at += run.len;
    }
    runs.last().copied().unwrap_or_default()
}

pub(super) fn end_rows_with_soft_hyphens(
    fragments: &mut [crate::view::shaper::LineFragment],
    text: &str,
) {
    for k in 1..fragments.len() {
        let (before, after) = fragments.split_at_mut(k);
        let (prev, frag) = (&mut before[k - 1], &mut after[0]);
        if prev.hard_break || prev.byte_range.end != frag.byte_range.start {
            continue;
        }
        let moved = text[frag.byte_range.clone()]
            .chars()
            .take_while(|&c| c == SOFT_HYPHEN)
            .count();
        if moved == 0 || moved == frag.char_range.len() {
            continue;
        }
        let bytes = moved * SOFT_HYPHEN.len_utf8();
        let end = prev.xs.last().copied().unwrap_or(0.0);
        prev.xs.extend(std::iter::repeat_n(end, moved));
        prev.byte_range.end += bytes;
        prev.char_range.end += moved;
        frag.byte_range.start += bytes;
        frag.char_range.start += moved;
        frag.xs.drain(..moved);
    }
}
