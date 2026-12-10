//! Find and replace over a document: a query, the matches it has in the
//! document's text, the next and previous match from a selection, and the
//! edits that replace one match or all of them as one undo step.
//!
//! Headless, like the rest of the engine: nothing here draws. The view's
//! half, the highlights of every match and of the current one, is
//! [`crate::view::search`]. Nothing runs unless an application asks: there
//! is no search state on a document, only functions over its text and a
//! [`SearchQuery`], and the one command that applies replacements, which
//! [`crate::document::search::feature`] puts on a kit's documents.
//!
//! # Matching
//!
//! A match lies inside one block's text, as in ProseMirror, where it lies
//! inside one textblock: a query never matches across a block boundary.
//! An inline atom (a citation, an image) is its one sentinel character
//! (U+FFFC) in the text, and an inline container's open and close tokens
//! are sentinels too, so a query matches the text inside a container but
//! never across one of its edges. What an atom or a renderer *draws* is
//! not in the document and is never matched.
//!
//! A [`SearchQuery`] is plain text, matched character by character, with
//! case folded unless [`SearchQuery::case_sensitive`]; or, with
//! [`SearchQuery::regexp`], a [`Pattern`] the application compiles with
//! the regular-expression engine of its choice (this crate takes no
//! dependency on one). [`SearchQuery::whole_word`] drops a match that has
//! a word character on both sides of either end.
//!
//! # Replacing
//!
//! `replacements` turns a match into the edits that replace it, reading
//! `$&` and `$1`..`$9` in the replacement as ProseMirror does: the first
//! use of a group keeps that part of the document in place (with its
//! formatting and its atoms), a later use copies its text. The edits are
//! applied by one registered command (`REPLACE_COMMAND`, built by
//! `replace_command`), which types each one over its range as the user
//! would — so the new text takes the formatting of the text it replaces
//! (`marksAcross`) — but without input rules or plugin hooks, since the
//! text is not typed. However many edits it carries, they are one undo
//! entry. [`replace_next_command`] and [`replace_all_command`] build it
//! for ProseMirror's `replaceNext` and `replaceAll`.
//!
//! # Attribution
//!
//! A port of [prosemirror-search](https://github.com/ProseMirror/prosemirror-search)
//! at 647a36f (MIT, Copyright (C) 2024 by Marijn Haverbeke
//! <marijn@haverbeke.berlin> and others). See `NOTICE` for the license and
//! for what was ported and what differs.

use std::fmt;
use std::ops::Range as StdRange;
use std::rc::Rc;

use crate::engine::command::{ArgValue, CommandArgs, CommandStep, Granularity};
use crate::engine::{Command, Editor, Selection};
use crate::model::{Document, Range, Result};

pub(crate) const REPLACE_COMMAND: &str = "proseframe.search.replace";

/// A compiled pattern: what a regular-expression query matches with. The
/// application builds one from its own engine (the `regex` crate, say), with
/// the query's case setting already in it.
pub trait Pattern {
    /// The first match in `haystack` that starts at or after byte `start`,
    /// with its capture groups. Offsets are UTF-8 bytes into `haystack`.
    fn find_at(&self, haystack: &str, start: usize) -> Option<PatternMatch>;
}

impl fmt::Debug for dyn Pattern + '_ {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("dyn Pattern").finish_non_exhaustive()
    }
}

/// One match of a [`Pattern`]: its byte range and its groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternMatch {
    /// The whole match, in bytes.
    pub range: StdRange<usize>,
    /// Group 1, 2, ... (group 0 is [`PatternMatch::range`]); `None` for a
    /// group that took no part in the match.
    pub groups: Vec<Option<StdRange<usize>>>,
}

/// A predicate that drops matches: ProseMirror's `filter`.
pub type MatchFilter = Rc<dyn Fn(&Document, &SearchMatch) -> bool>;

/// What to look for ([module docs](self)).
#[derive(Clone)]
pub struct SearchQuery {
    search: String,
    case_sensitive: bool,
    whole_word: bool,
    literal: bool,
    regexp: bool,
    pattern: Option<Rc<dyn Pattern>>,
    replace: String,
    filter: Option<MatchFilter>,
}

impl fmt::Debug for SearchQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SearchQuery")
            .field("search", &self.search)
            .field("case_sensitive", &self.case_sensitive)
            .field("whole_word", &self.whole_word)
            .field("literal", &self.literal)
            .field("regexp", &self.regexp)
            .field("compiled", &self.pattern.is_some())
            .field("replace", &self.replace)
            .field("filtered", &self.filter.is_some())
            .finish()
    }
}

impl PartialEq for SearchQuery {
    /// ProseMirror's `eq`: the search, the replacement and the options. The
    /// pattern and the filter are not compared.
    fn eq(&self, other: &SearchQuery) -> bool {
        self.search == other.search
            && self.replace == other.replace
            && self.case_sensitive == other.case_sensitive
            && self.regexp == other.regexp
            && self.whole_word == other.whole_word
            && self.literal == other.literal
            && self.pattern.is_some() == other.pattern.is_some()
    }
}

impl SearchQuery {
    /// A plain-text query for `search`: case folded, any word, `\n` `\r`
    /// `\t` and `\\` in it read as the characters they name.
    pub fn new(search: impl Into<String>) -> SearchQuery {
        SearchQuery {
            search: search.into(),
            case_sensitive: false,
            whole_word: false,
            literal: false,
            regexp: false,
            pattern: None,
            replace: String::new(),
            filter: None,
        }
    }

    /// Match case exactly.
    #[must_use]
    pub fn case_sensitive(mut self, on: bool) -> SearchQuery {
        self.case_sensitive = on;
        self
    }

    /// Only matches with no word character on both sides of either end.
    #[must_use]
    pub fn whole_word(mut self, on: bool) -> SearchQuery {
        self.whole_word = on;
        self
    }

    /// Take `\n`, `\r`, `\t` and `\\` in the search and the replacement
    /// as they are, not as the characters they name.
    #[must_use]
    pub fn literal(mut self, on: bool) -> SearchQuery {
        self.literal = on;
        self
    }

    /// A regular-expression query: `pattern` is the search compiled by the
    /// application's engine, or `None` when it did not compile, which
    /// makes the query invalid ([`SearchQuery::is_valid`]).
    #[must_use]
    pub fn regexp(mut self, pattern: Option<Rc<dyn Pattern>>) -> SearchQuery {
        self.regexp = true;
        self.pattern = pattern;
        self
    }

    /// The replacement, with `$&` and `$1`..`$9` (`replacements`).
    #[must_use]
    pub fn replace(mut self, replace: impl Into<String>) -> SearchQuery {
        self.replace = replace.into();
        self
    }

    /// Drop the matches `filter` answers `false` for.
    #[must_use]
    pub fn filter(mut self, filter: MatchFilter) -> SearchQuery {
        self.filter = Some(filter);
        self
    }

    /// The search text.
    pub fn search(&self) -> &str {
        &self.search
    }

    /// The replacement text.
    pub fn replacement(&self) -> &str {
        &self.replace
    }

    /// Whether case is matched exactly.
    pub fn is_case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    /// Whether whole words only.
    pub fn is_whole_word(&self) -> bool {
        self.whole_word
    }

    /// Whether this is a regular-expression query.
    pub fn is_regexp(&self) -> bool {
        self.regexp
    }

    /// Not empty and, for a regular expression, compiled.
    pub fn is_valid(&self) -> bool {
        !self.search.is_empty() && (!self.regexp || self.pattern.is_some())
    }

    fn unquote(&self, s: &str) -> String {
        if self.literal {
            return s.to_owned();
        }
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.peek() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('\\') => out.push('\\'),
                    _ => {
                        out.push(c);
                        continue;
                    }
                }
                chars.next();
            } else {
                out.push(c);
            }
        }
        out
    }

    fn needle(&self) -> Vec<char> {
        let s = self.unquote(&self.search);
        if self.case_sensitive {
            s.chars().collect()
        } else {
            s.chars().map(fold).collect()
        }
    }

    fn keeps(&self, doc: &Document, chars: &[char], m: &SearchMatch, text_start: usize) -> bool {
        (!self.whole_word
            || (word_boundary(chars, m.range.start - text_start)
                && word_boundary(chars, m.range.end - text_start)))
            && self.filter.as_ref().is_none_or(|f| f(doc, m))
    }
}

/// One match in the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    /// The matched positions.
    pub range: Range,
    /// The block the match is in.
    pub block: usize,
    /// The groups of a regular-expression match in document positions:
    /// `groups[0]` is the whole match, then group 1, 2, ...; `None` for a
    /// group that took no part. A plain-text match has its range alone.
    pub groups: Vec<Option<Range>>,
}

fn fold(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

fn word_boundary(chars: &[char], at: usize) -> bool {
    let before = at.checked_sub(1).and_then(|i| chars.get(i)).copied();
    let after = chars.get(at).copied();
    match (before, after) {
        (Some(b), Some(a)) => !(is_word(b) && is_word(a)),
        _ => true,
    }
}

struct BlockText {
    index: usize,
    start: usize,
    chars: Vec<char>,
}

impl BlockText {
    fn read(doc: &Document, index: usize) -> Option<BlockText> {
        let block = doc.block(index)?;
        let text = doc.block_text(index)?;
        Some(BlockText {
            index,
            start: block.text_range().start,
            chars: text.chars().collect(),
        })
    }

    fn end(&self) -> usize {
        self.start + self.chars.len()
    }

    fn first(&self, query: &SearchQuery, from: usize, to: usize) -> Option<(usize, usize, Groups)> {
        if from >= to {
            return None;
        }
        match &query.pattern {
            Some(pattern) if query.regexp => {
                let (haystack, bytes) = utf8(&self.chars[..to]);
                let mut start_byte = bytes[from];
                loop {
                    let m = pattern.find_at(&haystack, start_byte)?;
                    let start = char_at(&bytes, m.range.start);
                    let end = char_at(&bytes, m.range.end);
                    if end > start {
                        let groups = m
                            .groups
                            .iter()
                            .map(|g| {
                                g.as_ref()
                                    .map(|g| char_at(&bytes, g.start)..char_at(&bytes, g.end))
                            })
                            .collect();
                        return Some((start, end, groups));
                    }
                    let next = start + 1;
                    if next >= to {
                        return None;
                    }
                    start_byte = bytes[next];
                }
            }
            Some(_) | None if query.regexp => None,
            _ => {
                let needle = query.needle();
                let n = needle.len();
                if n == 0 || to - from < n {
                    return None;
                }
                (from..=to - n)
                    .find(|&i| self.matches_at(&needle, i, query.case_sensitive))
                    .map(|i| (i, i + n, Vec::new()))
            }
        }
    }

    #[cfg(feature = "internals")]
    fn last(&self, query: &SearchQuery, from: usize, to: usize) -> Option<(usize, usize, Groups)> {
        if from >= to {
            return None;
        }
        if query.regexp {
            let mut found = None;
            let mut at = from;
            while let Some(m) = self.first(query, at, to) {
                at = m.0 + 1;
                found = Some(m);
            }
            return found;
        }
        let needle = query.needle();
        let n = needle.len();
        if n == 0 || to - from < n {
            return None;
        }
        (from..=to - n)
            .rev()
            .find(|&i| self.matches_at(&needle, i, query.case_sensitive))
            .map(|i| (i, i + n, Vec::new()))
    }

    fn matches_at(&self, needle: &[char], i: usize, case_sensitive: bool) -> bool {
        self.chars[i..i + needle.len()]
            .iter()
            .zip(needle)
            .all(|(&c, &n)| if case_sensitive { c == n } else { fold(c) == n })
    }

    fn to_match(&self, (start, end, groups): (usize, usize, Groups)) -> SearchMatch {
        let at = |i: usize| self.start + i;
        let mut all = vec![Some(Range::new(at(start), at(end)))];
        all.extend(
            groups
                .into_iter()
                .map(|g| g.map(|g| Range::new(at(g.start), at(g.end)))),
        );
        SearchMatch {
            range: Range::new(at(start), at(end)),
            block: self.index,
            groups: all,
        }
    }
}

type Groups = Vec<Option<StdRange<usize>>>;

fn utf8(chars: &[char]) -> (String, Vec<usize>) {
    let mut s = String::with_capacity(chars.len());
    let mut bytes = Vec::with_capacity(chars.len() + 1);
    for &c in chars {
        bytes.push(s.len());
        s.push(c);
    }
    bytes.push(s.len());
    (s, bytes)
}

fn char_at(bytes: &[usize], byte: usize) -> usize {
    match bytes.binary_search(&byte) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    }
}

fn blocks_between(doc: &Document, from: usize, to: usize) -> StdRange<usize> {
    let first = doc.block_at(from.min(doc.len())).index;
    let last = doc.block_at(to.min(doc.len())).index;
    first..last + 1
}

crate::model::pub_for_internals_item! {
    /// The first match in `from..to` (`SearchQuery.findNext`): starting at or
    /// after `from`, ending by `to`.
    pub fn find_next(
        doc: &Document,
        query: &SearchQuery,
        from: usize,
        to: usize,
    ) -> Option<SearchMatch> {
        if !query.is_valid() {
            return None;
        }
        let to = to.min(doc.len());
        let mut from = from;
        loop {
            if from >= to {
                return None;
            }
            let found = blocks_between(doc, from, to).find_map(|index| {
                let text = BlockText::read(doc, index)?;
                let lo = from.max(text.start) - text.start;
                let hi = to.min(text.end()).saturating_sub(text.start);
                if from > text.end() || lo >= hi {
                    return None;
                }
                text.first(query, lo, hi)
                    .map(|m| (text.to_match(m), text.chars, text.start))
            });
            let (m, chars, start) = found?;
            if query.keeps(doc, &chars, &m, start) {
                return Some(m);
            }
            from = m.range.start + 1;
        }
    }
}

#[cfg(feature = "internals")]
pub(crate) fn find_prev(
    doc: &Document,
    query: &SearchQuery,
    from: usize,
    to: usize,
) -> Option<SearchMatch> {
    if !query.is_valid() {
        return None;
    }
    let mut from = from.min(doc.len());
    loop {
        if from <= to {
            return None;
        }
        let found = blocks_between(doc, to, from).rev().find_map(|index| {
            let text = BlockText::read(doc, index)?;
            let lo = to.max(text.start).saturating_sub(text.start);
            let hi = from.min(text.end()).saturating_sub(text.start);
            if to > text.end() || lo >= hi {
                return None;
            }
            text.last(query, lo, hi)
                .map(|m| (text.to_match(m), text.chars, text.start))
        });
        let (m, chars, start) = found?;
        if query.keeps(doc, &chars, &m, start) {
            return Some(m);
        }
        from = m.range.end - 1;
    }
}

/// Every match, in document order, inside `scope` or the whole document:
/// what the highlights show and the count counts (`buildMatchDeco`).
pub fn find_all(doc: &Document, query: &SearchQuery, scope: Option<Range>) -> Vec<SearchMatch> {
    let mut out = Vec::new();
    if !query.is_valid() {
        return out;
    }
    let (from, to) = bounds(doc, scope);
    for index in blocks_between(doc, from, to) {
        let Some(text) = BlockText::read(doc, index) else {
            continue;
        };
        let hi = to.min(text.end()).saturating_sub(text.start);
        let mut lo = from.max(text.start).saturating_sub(text.start);
        while let Some(found) = text.first(query, lo, hi) {
            let m = text.to_match(found);
            if query.keeps(doc, &text.chars, &m, text.start) {
                lo = m.range.end - text.start;
                out.push(m);
            } else {
                lo = m.range.start - text.start + 1;
            }
        }
    }
    out
}

/// Every match, in document order, inside `scope` or the whole document,
/// in what the document reads as ([`crate::engine::drawn::Drawn::reading`]):
/// drawn runs and letters shown in place of stored ones read in place, and
/// the stored letters of hidden text left out. So a drawn full stop is
/// found, a case-sensitive "So" finds a stored "so" shown as "So", and a
/// hidden word is not found. `drawn` is what is drawn in `doc` as it
/// stands ([`crate::document::Read::drawn`]).
///
/// A match is reported as the document positions it reads over: a drawn
/// character stands at its run's position, so a match of drawn characters
/// alone is an empty range there. It never crosses a block boundary.
/// [`SearchQuery::whole_word`] reads the words of the reading, and a
/// filter is given each match as reported.
pub fn find_all_as_read(
    doc: &Document,
    drawn: &crate::engine::drawn::Drawn,
    query: &SearchQuery,
    scope: Option<Range>,
) -> Vec<SearchMatch> {
    find_all_as_read_where(doc, drawn, query, scope, &|_| true)
}

/// [`find_all_as_read`] reading only the runs drawn between characters
/// that `reads` accepts: a run it refuses is not in the reading, so no
/// match starts, ends or runs through its letters. For a host whose drawn
/// text is not what a reader means to find (a citation's author and year).
pub fn find_all_as_read_where(
    doc: &Document,
    drawn: &crate::engine::drawn::Drawn,
    query: &SearchQuery,
    scope: Option<Range>,
    reads: &dyn Fn(&crate::engine::drawn::DrawnRun) -> bool,
) -> Vec<SearchMatch> {
    let mut out = Vec::new();
    if !query.is_valid() {
        return out;
    }
    let (from, to) = bounds(doc, scope);
    for index in blocks_between(doc, from, to) {
        let Some(block) = doc.block(index) else {
            continue;
        };
        let text = block.text_range();
        let clipped = Range::new(text.start.max(from), text.end.min(to));
        if clipped.start > clipped.end {
            continue;
        }
        let read = ReadText::of(drawn.reading(doc, clipped), index, drawn, reads);
        let hi = read.text.chars.len();
        let mut lo = 0;
        while let Some(found) = read.text.first(query, lo, hi) {
            let (start, end) = (found.0, found.1);
            let m = read.to_match(found);
            let words = !query.whole_word
                || (word_boundary(&read.text.chars, start) && word_boundary(&read.text.chars, end));
            if words && query.filter.as_ref().is_none_or(|f| f(doc, &m)) {
                lo = end;
                out.push(m);
            } else {
                lo = start + 1;
            }
        }
    }
    out
}

struct ReadText {
    text: BlockText,
    before: Vec<usize>,
    after: Vec<usize>,
}

impl ReadText {
    fn of(
        reading: crate::engine::drawn::Reading,
        index: usize,
        drawn: &crate::engine::drawn::Drawn,
        reads: &dyn Fn(&crate::engine::drawn::DrawnRun) -> bool,
    ) -> ReadText {
        use crate::engine::drawn::ReadingPiece;
        let mut before = Vec::new();
        let mut after = Vec::new();
        let mut chars: Vec<char> = Vec::new();
        for (bytes, piece) in &reading.pieces {
            if let ReadingPiece::Drawn(pos) = piece
                && drawn.at(*pos).is_some_and(|run| !reads(run))
            {
                continue;
            }
            chars.extend(reading.text[bytes.clone()].chars());
            let n = reading.text[bytes.clone()].chars().count();
            match piece {
                ReadingPiece::Stored(range) | ReadingPiece::Shown(range) => {
                    before.extend((0..n).map(|k| range.start + k));
                    after.extend((0..n).map(|k| range.start + k + 1));
                }
                ReadingPiece::Drawn(pos) => {
                    before.extend(std::iter::repeat_n(*pos, n));
                    after.extend(std::iter::repeat_n(*pos, n));
                }
            }
        }
        ReadText {
            text: BlockText {
                index,
                start: 0,
                chars,
            },
            before,
            after,
        }
    }

    fn range(&self, chars: StdRange<usize>) -> Range {
        if chars.is_empty() {
            let at = self
                .before
                .get(chars.start)
                .or(self.after.last())
                .copied()
                .unwrap_or_default();
            return Range::new(at, at);
        }
        Range::new(self.before[chars.start], self.after[chars.end - 1])
    }

    fn to_match(&self, (start, end, groups): (usize, usize, Groups)) -> SearchMatch {
        let range = self.range(start..end);
        let mut all = vec![Some(range)];
        all.extend(groups.into_iter().map(|g| g.map(|g| self.range(g))));
        SearchMatch {
            range,
            block: self.text.index,
            groups: all,
        }
    }
}

fn bounds(doc: &Document, scope: Option<Range>) -> (usize, usize) {
    match scope {
        Some(r) => (r.start, r.end.min(doc.len())),
        None => (0, doc.len()),
    }
}

crate::model::pub_for_internals_item! {
    /// The match after a selection of `cur_from..cur_to`, wrapping to the
    /// start of the scope when `wrap` (`nextMatch`).
    pub fn next_match(
        doc: &Document,
        query: &SearchQuery,
        scope: Option<Range>,
        wrap: bool,
        cur_from: usize,
        cur_to: usize,
    ) -> Option<SearchMatch> {
        let (from, to) = bounds(doc, scope);
        find_next(doc, query, cur_to.max(from), to).or_else(|| {
            wrap.then(|| find_next(doc, query, from, cur_from.min(to)))
                .flatten()
        })
    }
}

#[cfg(feature = "internals")]
/// The match before a selection of `cur_from..cur_to`, wrapping to the end
/// of the scope when `wrap` (`prevMatch`).
pub fn prev_match(
    doc: &Document,
    query: &SearchQuery,
    scope: Option<Range>,
    wrap: bool,
    cur_from: usize,
    cur_to: usize,
) -> Option<SearchMatch> {
    let (from, to) = bounds(doc, scope);
    find_prev(doc, query, cur_from.min(to), from).or_else(|| {
        wrap.then(|| find_prev(doc, query, to, cur_to.max(from)))
            .flatten()
    })
}

#[cfg(feature = "internals")]
/// The selection of a match: anchor at its start, head at its end.
pub fn select(m: &SearchMatch) -> Selection {
    Selection::new(m.range.start, m.range.end)
}

crate::model::pub_for_internals_item! {
    /// One edit of a replacement: `range` becomes `text`.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Replacement {
        /// What is replaced (empty for a pure insertion).
        pub range: Range,
        /// What it becomes (empty for a pure deletion).
        pub text: String,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Text(String),
    Group { group: usize, copy: bool },
}

fn parse_replacement(text: &str) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut highest: i64 = -1;
    let add = |parts: &mut Vec<Part>, s: &str| {
        if let Some(Part::Text(last)) = parts.last_mut() {
            last.push_str(s);
        } else if !s.is_empty() {
            parts.push(Part::Text(s.to_owned()));
        }
    };
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut run = String::new();
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match (c, next) {
            ('$', Some('$')) => {
                run.push('$');
                i += 2;
            }
            ('$', Some(n)) if n == '&' || n.is_ascii_digit() => {
                add(&mut parts, &run);
                run.clear();
                let group = if n == '&' {
                    0
                } else {
                    n as usize - '0' as usize
                };
                if highest >= group as i64 {
                    parts.push(Part::Group { group, copy: true });
                } else {
                    highest = if group == 0 { 1000 } else { group as i64 };
                    parts.push(Part::Group { group, copy: false });
                }
                i += 2;
            }
            _ => {
                run.push(c);
                i += 1;
            }
        }
    }
    add(&mut parts, &run);
    parts
}

crate::model::pub_for_internals_item! {
    /// The edits that replace match `m` with the query's replacement
    /// (`getReplacements`), in document order. Parts of the match a group
    /// keeps are left out of the edits, so their formatting and atoms stay.
    pub fn replacements(doc: &Document, query: &SearchQuery, m: &SearchMatch) -> Vec<Replacement> {
        let mut out = Vec::new();
        let mut frag = String::new();
        let mut pos = m.range.start;
        let groups: Vec<Option<Range>> = if m.groups.is_empty() {
            vec![Some(m.range)]
        } else {
            m.groups.clone()
        };
        for part in parse_replacement(&query.unquote(&query.replace)) {
            match part {
                Part::Text(s) => frag.push_str(&s),
                Part::Group { group, copy } => {
                    let Some(Some(span)) = groups.get(group) else {
                        continue;
                    };
                    if copy {
                        let text = doc.text_range(*span);
                        frag.extend(text.chars().filter(|&c| c != crate::model::atoms::SENTINEL));
                    } else {
                        if !frag.is_empty() || span.start > pos {
                            out.push(Replacement {
                                range: Range::new(pos, span.start),
                                text: std::mem::take(&mut frag),
                            });
                        }
                        pos = span.end;
                    }
                }
            }
        }
        if !frag.is_empty() || pos < m.range.end {
            out.push(Replacement {
                range: Range::new(pos, m.range.end),
                text: frag,
            });
        }
        out
    }
}

pub(crate) fn map_through(pos: usize, edits: &[Replacement], assoc: i8) -> usize {
    let mut sorted: Vec<&Replacement> = edits.iter().collect();
    sorted.sort_by_key(|e| e.range.start);
    let mut shift: isize = 0;
    for e in sorted {
        let inserted = e.text.chars().count() as isize;
        let removed = e.range.len() as isize;
        if e.range.end < pos || (e.range.end == pos && !e.range.is_empty()) {
            shift += inserted - removed;
        } else if e.range.end == pos {
            if assoc > 0 {
                shift += inserted;
            }
        } else if e.range.start < pos {
            let to = e.range.start as isize + shift + if assoc > 0 { inserted } else { 0 };
            return usize::try_from(to).unwrap_or(0);
        } else {
            break;
        }
    }
    usize::try_from(pos as isize + shift).unwrap_or(0)
}

pub(crate) fn replace_command(
    edits: &[Replacement],
    select: Option<Range>,
    outer: bool,
) -> Command {
    let list: Vec<ArgValue> = edits
        .iter()
        .map(|e| {
            ArgValue::from(
                CommandArgs::new()
                    .with("from", e.range.start as i64)
                    .with("to", e.range.end as i64)
                    .with("text", e.text.clone()),
            )
        })
        .collect();
    let mut args = CommandArgs::new().with("edits", list);
    if let Some(r) = select {
        args = args
            .with("select_from", r.start as i64)
            .with("select_to", r.end as i64)
            .with("select_outer", outer);
    }
    Command::Custom {
        name: REPLACE_COMMAND.to_owned(),
        args,
    }
}

fn read_edits(args: &CommandArgs) -> Vec<Replacement> {
    args.list("edits")
        .unwrap_or_default()
        .iter()
        .filter_map(|e| {
            let e = e.as_map()?;
            let from = usize::try_from(e.int("from")?).ok()?;
            let to = usize::try_from(e.int("to")?).ok()?;
            (from <= to).then(|| Replacement {
                range: Range::new(from, to),
                text: e.str("text").unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

pub(crate) fn apply_replacements(ed: &mut Editor, args: &CommandArgs) -> Result<CommandStep> {
    let mut edits = read_edits(args);
    if edits.is_empty() {
        return Ok(CommandStep::done());
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.range.start));
    let len = ed.document().len();
    if edits
        .iter()
        .any(|e| e.range.start == 0 || e.range.end > len)
    {
        return Ok(CommandStep::done());
    }
    ed.grouped(|ed| {
        for e in &edits {
            if e.range.is_empty() && e.text.is_empty() {
                continue;
            }
            ed.set_selection(Selection::new(e.range.start, e.range.end))?;
            if e.text.is_empty() {
                ed.execute(Command::DeleteBackward(Granularity::Grapheme))?;
            } else {
                ed.execute(Command::InsertText(e.text.clone()))?;
            }
        }
        Ok(())
    })?;
    let select = args
        .int("select_from")
        .zip(args.int("select_to"))
        .and_then(|(a, b)| Some((usize::try_from(a).ok()?, usize::try_from(b).ok()?)));
    if let Some((a, b)) = select {
        let outer = args.bool("select_outer").unwrap_or(false);
        let (sa, sb) = if outer { (-1, 1) } else { (1, -1) };
        let a = map_through(a, &edits, sa);
        let b = map_through(b, &edits, sb).max(a);
        ed.set_selection(Selection::new(a, b))?;
    }
    Ok(CommandStep::scroll())
}

/// ProseMirror's `replaceNext` (and, with `move_forward` false,
/// `replaceCurrent`): when the selection is a match, replace it and select
/// the next one (or, with nothing after it or not moving forward, the
/// replacement); when it is not, select the next match without replacing
/// (`replaceCurrent` answers `None`). `None` when nothing matches.
pub fn replace_next_command(
    doc: &Document,
    query: &SearchQuery,
    scope: Option<Range>,
    selection: Range,
    wrap: bool,
    move_forward: bool,
) -> Option<ReplaceStep> {
    if !query.is_valid() {
        return None;
    }
    let next = next_match(doc, query, scope, wrap, selection.start, selection.start)?;
    if selection == next.range {
        let edits = replacements(doc, query, &next);
        let after = move_forward
            .then(|| next_match(doc, query, scope, wrap, next.range.start, next.range.end))
            .flatten()
            .filter(|a| a.range != next.range);
        let command = match &after {
            Some(a) => replace_command(&edits, Some(a.range), false),
            None => replace_command(&edits, Some(next.range), true),
        };
        Some(ReplaceStep::Replace {
            command,
            replaced: next,
            selected: after,
        })
    } else if !move_forward {
        None
    } else {
        Some(ReplaceStep::Select(next))
    }
}

/// What [`replace_next_command`] would do.
#[derive(Clone, Debug, PartialEq)]
pub enum ReplaceStep {
    /// The selection was not a match: select this one (set the editor's
    /// selection to `select` of it).
    Select(SearchMatch),
    /// Replace `replaced` with `command`, which selects `selected` after
    /// it, or the replacement when `None`.
    Replace {
        /// The command to execute.
        command: Command,
        /// The match it replaces.
        replaced: SearchMatch,
        /// The match it selects afterwards.
        selected: Option<SearchMatch>,
    },
}

/// ProseMirror's `replaceAll`: the command that replaces every match the
/// query has inside `scope`, except those `skip` answers `true` for, as
/// one undo step, and how many it replaces. `None` when there is nothing
/// to replace.
pub fn replace_all_command(
    doc: &Document,
    query: &SearchQuery,
    scope: Option<Range>,
    skip: impl Fn(&SearchMatch) -> bool,
) -> Option<(Command, usize)> {
    let matches: Vec<SearchMatch> = find_all(doc, query, scope)
        .into_iter()
        .filter(|m| !skip(m))
        .collect();
    if matches.is_empty() {
        return None;
    }
    let edits: Vec<Replacement> = matches
        .iter()
        .flat_map(|m| replacements(doc, query, m))
        .collect();
    Some((replace_command(&edits, None, false), matches.len()))
}
