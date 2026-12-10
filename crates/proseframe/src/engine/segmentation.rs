//! Grapheme and word boundaries on a block's text.
//!
//! Everything here works on one block's text (no markers) in *code point*
//! offsets, which is what the model's positions are made of.
//!
//! An inline atom's sentinel (U+FFFC) counts as a **word of its own**, so
//! a double click selects the whole citation and word-wise movement stops
//! at its edges.
//!
//! An inline container's boundary tokens are U+FFFC too, and are not
//! words. The engine hands these functions a block's text with each
//! token written out first ([`crate::engine::stops`]): a token a press
//! crosses as U+FFFD, a word boundary that is no word, and a token folded
//! into the stop beside it as U+2060 WORD JOINER, which joins the words on
//! its two sides as if it were not there
//! (`docs/tickets/proseframe-inline-containers.md`, row 19).

use crate::model::Range;
use crate::model::atoms::SENTINEL;
use crate::model::encoding::{byte_offset, code_point_offset};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) const TOKEN_BOUNDARY: char = '\u{fffd}';

pub(crate) const TOKEN_JOINED: char = '\u{2060}';

fn cp_to_byte(text: &str, cp: usize) -> usize {
    byte_offset(text, cp).unwrap_or(text.len())
}

fn byte_to_cp(text: &str, byte: usize) -> usize {
    code_point_offset(text, byte).unwrap_or_else(|| text.chars().count())
}

pub(crate) fn next_grapheme(text: &str, cp: usize) -> Option<usize> {
    let b = cp_to_byte(text, cp);
    if b >= text.len() {
        return None;
    }
    let g = text[b..].graphemes(true).next()?;
    Some(byte_to_cp(text, b + g.len()))
}

/// The code point offset of the start of the grapheme cluster before `cp`
/// (`None` at the start).
pub fn prev_grapheme(text: &str, cp: usize) -> Option<usize> {
    if cp == 0 {
        return None;
    }
    let b = cp_to_byte(text, cp);
    let g = text[..b].graphemes(true).next_back()?;
    Some(byte_to_cp(text, b - g.len()))
}

fn words_in(text: &str, lo: usize, hi: usize, cp_lo: usize) -> Vec<Range> {
    let mut cp = cp_lo;
    let mut out = Vec::new();
    for segment in text[lo..hi].split_word_bounds() {
        let n = segment.chars().count();
        if is_word(segment) {
            out.push(Range::new(cp, cp + n));
        }
        cp += n;
    }
    out
}

fn is_chunk_edge(bytes: &[u8], b: usize) -> bool {
    if b == 0 || b >= bytes.len() {
        return true;
    }
    match bytes[b - 1] {
        b'\n' => true,
        b' ' => bytes[b].is_ascii_graphic(),
        _ => false,
    }
}

fn chunk_start(bytes: &[u8], mut b: usize) -> usize {
    while !is_chunk_edge(bytes, b) {
        b -= 1;
    }
    b
}

fn chunk_end(bytes: &[u8], mut b: usize) -> usize {
    while !is_chunk_edge(bytes, b) {
        b += 1;
    }
    b.min(bytes.len())
}

fn locate(text: &str, cp: usize) -> (usize, usize) {
    match text.char_indices().nth(cp) {
        Some((b, _)) => (b, cp),
        None => (text.len(), text.chars().count()),
    }
}

fn words_forward(text: &str, cp: usize) -> impl Iterator<Item = Range> + '_ {
    let bytes = text.as_bytes();
    let (b, cp) = locate(text, cp);
    let lo = chunk_start(bytes, b);
    let mut next = Some((lo, cp - text[lo..b].chars().count()));
    std::iter::from_fn(move || {
        let (lo, cp_lo) = next?;
        if lo >= text.len() {
            next = None;
            return None;
        }
        let hi = chunk_end(bytes, lo + 1);
        next = Some((hi, cp_lo + text[lo..hi].chars().count()));
        Some(words_in(text, lo, hi, cp_lo))
    })
    .flatten()
}

fn words_backward(text: &str, cp: usize) -> impl Iterator<Item = Range> + '_ {
    let bytes = text.as_bytes();
    let (b, cp) = locate(text, cp);
    let hi = chunk_end(bytes, b);
    let mut next = Some((hi, cp + text[b..hi].chars().count()));
    std::iter::from_fn(move || {
        let (hi, cp_hi) = next?;
        if hi == 0 {
            next = None;
            return None;
        }
        let lo = chunk_start(bytes, hi - 1);
        let cp_lo = cp_hi - text[lo..hi].chars().count();
        next = Some((lo, cp_lo));
        Some(words_in(text, lo, hi, cp_lo).into_iter().rev())
    })
    .flatten()
}

pub(crate) fn is_word(segment: &str) -> bool {
    segment
        .chars()
        .any(|c| c.is_alphanumeric() || c == SENTINEL)
}

pub(crate) fn next_word_end(text: &str, cp: usize) -> Option<usize> {
    words_forward(text, cp).map(|w| w.end).find(|&end| end > cp)
}

/// The start of the previous word before `cp` (`None` when no word precedes).
pub fn prev_word_start(text: &str, cp: usize) -> Option<usize> {
    words_backward(text, cp)
        .map(|w| w.start)
        .find(|&start| start < cp)
}

pub(crate) fn word_at(text: &str, cp: usize) -> Option<Range> {
    if let Some(w) = words_forward(text, cp)
        .take_while(|w| w.start <= cp)
        .find(|w| cp < w.end)
    {
        return Some(w);
    }
    if let Some(w) = words_backward(text, cp).find(|w| w.end <= cp) {
        return Some(w);
    }
    words_forward(text, cp).next()
}

pub(crate) fn trimmed(text: &str, range: Range) -> Range {
    let chars: Vec<char> = text.chars().collect();
    let mut start = range.start.min(chars.len());
    let mut end = range.end.min(chars.len());
    while start < end && chars[start].is_whitespace() {
        start += 1;
    }
    while end > start && chars[end - 1].is_whitespace() {
        end -= 1;
    }
    Range::new(start, end)
}

pub(crate) fn quote_opens_at(text: &str, cp: usize) -> bool {
    match text.chars().nth(cp.wrapping_sub(1)) {
        None => true,
        Some(c) => c.is_whitespace() || matches!(c, '(' | '[' | '{' | '“' | '‘' | '"' | '\''),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphemes_span_combining_sequences() {
        let t = "ae\u{301}b";
        assert_eq!(next_grapheme(t, 0), Some(1));
        assert_eq!(next_grapheme(t, 1), Some(3));
        assert_eq!(next_grapheme(t, 3), Some(4));
        assert_eq!(next_grapheme(t, 4), None);
        assert_eq!(prev_grapheme(t, 3), Some(1));
        assert_eq!(prev_grapheme(t, 0), None);
        let flag = "🇬🇧x";
        assert_eq!(next_grapheme(flag, 0), Some(2));
        assert_eq!(prev_grapheme(flag, 2), Some(0));
    }

    #[test]
    fn words_skip_punctuation() {
        let t = "Hello, world. It's me";
        assert_eq!(next_word_end(t, 0), Some(5));
        assert_eq!(next_word_end(t, 5), Some(12));
        assert_eq!(next_word_end(t, 12), Some(18));
        assert_eq!(next_word_end(t, 21), None);
        assert_eq!(prev_word_start(t, 21), Some(19));
        assert_eq!(prev_word_start(t, 19), Some(14));
        assert_eq!(prev_word_start(t, 0), None);
        assert_eq!(word_at(t, 8), Some(Range::new(7, 12)));
        assert_eq!(word_at(t, 5), Some(Range::new(0, 5)));
        assert_eq!(word_at(t, 6), Some(Range::new(0, 5)));
        assert_eq!(word_at("   ", 1), None);
    }

    fn all_words(text: &str) -> Vec<Range> {
        words_in(text, 0, text.len(), 0)
    }

    #[test]
    fn an_atom_sentinel_is_a_word_of_its_own() {
        let t = "see \u{fffc} now";
        assert_eq!(
            all_words(t),
            vec![Range::new(0, 3), Range::new(4, 5), Range::new(6, 9)]
        );
        assert_eq!(word_at(t, 4), Some(Range::new(4, 5)));
        assert_eq!(next_word_end(t, 3), Some(5));
        assert_eq!(prev_word_start(t, 6), Some(4));
        let t = "e\u{301}\u{fffc}e\u{301}";
        assert_eq!(next_grapheme(t, 0), Some(2));
        assert_eq!(next_grapheme(t, 2), Some(3));
        assert_eq!(next_grapheme(t, 3), Some(5));
        assert_eq!(prev_grapheme(t, 3), Some(2));
        assert_eq!(prev_grapheme(t, 5), Some(3));
    }

    const PIECES: &[&str] = &[
        "a",
        "Zb",
        "7",
        "4",
        " ",
        "  ",
        "\n",
        "\r\n",
        "\r",
        "\t",
        "\u{a0}",
        "\u{2002}",
        "'",
        ".",
        ",",
        "-",
        "_",
        "!",
        "e\u{301}",
        "\u{301}",
        "\u{200d}",
        "👨\u{200d}👩",
        "🇬",
        "🇧",
        "日",
        "本",
        "テキ",
        "\u{fffc}",
        "x.y",
        "can't",
        "3.14",
    ];

    proptest::proptest! {
        #![proptest_config(proptest::test_runner::Config {
            rng_seed: proptest::test_runner::RngSeed::Fixed(0x7072_6f73_6566_7261),
            failure_persistence: Some(Box::new(
                proptest::test_runner::FileFailurePersistence::WithSource("proptest-regressions"),
            )),
            ..proptest::test_runner::Config::default()
        })]

        #[test]
        fn the_chunked_search_agrees_with_segmenting_the_whole_text(
            picks in proptest::collection::vec(0..PIECES.len(), 0..24)
        ) {
            let text: String = picks.iter().map(|&i| PIECES[i]).collect();
            let words = all_words(&text);
            let count = text.chars().count();
            for cp in 0..=count + 1 {
                let next = words.iter().map(|w| w.end).find(|&end| end > cp);
                let prev = words.iter().map(|w| w.start).rfind(|&start| start < cp);
                let at = words
                    .iter()
                    .find(|w| w.start <= cp && cp < w.end)
                    .or_else(|| words.iter().find(|w| w.end == cp))
                    .or_else(|| words.iter().rfind(|w| w.end < cp))
                    .or(words.first())
                    .copied();
                proptest::prop_assert_eq!(next_word_end(&text, cp), next, "{:?} at {}", text, cp);
                proptest::prop_assert_eq!(prev_word_start(&text, cp), prev, "{:?} at {}", text, cp);
                proptest::prop_assert_eq!(word_at(&text, cp), at, "{:?} at {}", text, cp);
            }
        }
    }

    #[test]
    fn a_word_key_in_a_long_paragraph_segments_a_few_words() {
        let text = "the quick brown fox jumps ".repeat(8_000);
        let bytes = text.as_bytes();
        for b in [1, text.len() / 2, text.len() - 3] {
            let (lo, hi) = (chunk_start(bytes, b), chunk_end(bytes, b + 1));
            assert!(lo <= b && b < hi && hi - lo <= 6, "{lo}..{hi} around {b}");
        }
        let mid = text.chars().count() / 2;
        assert_eq!(prev_word_start(&text, mid), Some(mid - 6));
        assert_eq!(next_word_end(&text, mid), Some(mid + 3));
        assert_eq!(word_at(&text, mid), Some(Range::new(mid, mid + 3)));
    }

    #[test]
    fn trimming_drops_whitespace_at_both_ends() {
        let t = "  two words \t";
        assert_eq!(trimmed(t, Range::new(0, 13)), Range::new(2, 11));
        assert_eq!(trimmed(t, Range::new(0, 2)), Range::new(2, 2));
        assert_eq!(trimmed(t, Range::new(4, 9)), Range::new(4, 9));
    }

    #[test]
    fn quotes() {
        assert!(quote_opens_at("", 0));
        assert!(quote_opens_at("say ", 4));
        assert!(quote_opens_at("(", 1));
        assert!(!quote_opens_at("say", 3));
    }
}
