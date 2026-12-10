use std::collections::BTreeSet;
use std::ops::Range;

use crate::engine::drawn::{DrawnPreview, DrawnRun};
use crate::engine::hidden::BlockHiding;
use crate::model::Mark;
use crate::view::layout::{BlockLayout, LaidOutAtom, LaidOutToken};
use crate::view::shaper::StyledRun;

/// A drawn run in a laid-out block ([`crate::engine::drawn`]): where its
/// characters are among the block's laid-out characters.
#[derive(Clone, Debug, PartialEq)]
pub struct LaidOutDrawn {
    /// Its position as an offset into the block's text: the offset of the
    /// character after its gap (the block's length for a run at its end).
    pub offset: usize,
    /// The laid-out offset of its first character.
    pub start: usize,
    /// Its characters.
    pub len: usize,
    /// What is drawn.
    pub text: String,
    /// The offset into the run drawn at [`Self::offset`] of its first
    /// character: 0 for a whole run, more for the second piece of a run a
    /// preview cuts. For the preview, the offset it stands at.
    pub inner: usize,
    /// This is the preview, whose characters no offset counts.
    pub preview: bool,
}

impl LaidOutDrawn {
    /// The laid-out offsets of its characters.
    pub fn laid(&self) -> Range<usize> {
        self.start..self.start + self.len
    }
}

impl BlockLayout {
    /// The laid-out offset of block offset `offset`, `inner` characters
    /// into the run drawn there (0 before it; clamped to its length). The
    /// offset itself in a block with no drawn run. A preview at that end
    /// is after it: no offset counts a preview's characters.
    pub fn layout_offset(&self, offset: usize, inner: usize) -> usize {
        layout_offset_in(&self.drawn, offset, inner)
    }

    /// The laid-out offset of the block's character at `offset`: after any
    /// run drawn in the gap before it.
    pub fn laid_char(&self, offset: usize) -> usize {
        self.layout_offset(offset, usize::MAX)
    }

    /// The block offset laid-out offset `laid` stands at, and how far into
    /// the run drawn there: for a gap among a run's characters (or at
    /// either edge of the run) the run's position and the offset into it,
    /// up to its length after it; among a preview's characters or at
    /// either edge of it, the preview's place; for any other, the block
    /// offset and 0. So `.0` is always the position's block offset, and
    /// the character at a laid-out offset that is no run's is the block's
    /// character at `.0`.
    pub fn block_offset(&self, laid: usize) -> (usize, usize) {
        block_offset_in(&self.drawn, laid)
    }

    /// The drawn run, or the preview, whose characters hold laid-out
    /// offset `laid`, the character's: `None` for a character of the
    /// block's own.
    pub fn drawn_at(&self, laid: usize) -> Option<&LaidOutDrawn> {
        self.drawn.iter().find(|run| run.laid().contains(&laid))
    }

    /// The drawn run at block offset `offset`'s gap, if one is laid out:
    /// its first piece when a preview cuts it. Never the preview.
    pub fn drawn_before(&self, offset: usize) -> Option<&LaidOutDrawn> {
        self.drawn
            .iter()
            .find(|run| run.offset == offset && !run.preview)
    }

    /// The laid-out characters of the preview, if it is in this block.
    pub fn preview_laid(&self) -> Option<Range<usize>> {
        preview_in(&self.drawn)
    }
}

pub(crate) fn layout_offset_in(drawn: &[LaidOutDrawn], offset: usize, inner: usize) -> usize {
    let mut out = offset;
    for run in drawn {
        if run.offset < offset {
            out += run.len;
            continue;
        }
        if run.offset > offset {
            break;
        }
        if run.preview {
            if inner > run.inner {
                out += run.len;
            } else {
                break;
            }
        } else {
            let into = inner.saturating_sub(run.inner).min(run.len);
            out += into;
            if into < run.len {
                break;
            }
        }
    }
    out
}

pub(crate) fn block_offset_in(drawn: &[LaidOutDrawn], laid: usize) -> (usize, usize) {
    let mut shift = 0;
    for run in drawn {
        if laid < run.start {
            break;
        }
        if laid <= run.start + run.len {
            let inner = if run.preview {
                run.inner
            } else {
                run.inner + laid - run.start
            };
            return (run.offset, inner);
        }
        shift += run.len;
    }
    (laid - shift, 0)
}

pub(crate) fn preview_in(drawn: &[LaidOutDrawn]) -> Option<Range<usize>> {
    drawn.iter().find(|run| run.preview).map(LaidOutDrawn::laid)
}

struct Entry<'a> {
    at: usize,
    text: &'a str,
    inner: usize,
    preview: bool,
    look: &'a DrawnRun,
}

pub(super) struct Spliced {
    pub(super) text: String,
    pub(super) runs: Vec<StyledRun>,
    pub(super) hiding: BlockHiding,
    pub(super) drawn: Vec<LaidOutDrawn>,
}

#[expect(
    clippy::too_many_arguments,
    reason = "the block's parts, each moved to laid-out offsets"
)]
pub(super) fn splice(
    text: &str,
    styled: &[StyledRun],
    atoms: &mut [LaidOutAtom],
    tokens: &mut [LaidOutToken],
    hiding: &BlockHiding,
    runs: &[(usize, DrawnRun)],
    preview: Option<&(usize, DrawnPreview)>,
    style: impl Fn(usize, &BTreeSet<Mark>, Option<u32>) -> StyledRun,
) -> Spliced {
    let preview_run = preview.map(|(at, preview)| (*at, preview.at.inner, preview.as_run()));
    let mut entries: Vec<Entry<'_>> = Vec::with_capacity(runs.len() + 2);
    let mut placed = preview_run.is_none();
    fn preview_entry((at, _, run): &(usize, usize, DrawnRun), inner: usize) -> Entry<'_> {
        Entry {
            at: *at,
            text: &run.text,
            inner,
            preview: true,
            look: run,
        }
    }
    for (at, run) in runs {
        if !placed && let Some((p, inner, _)) = preview_run.as_ref() {
            if *p < *at {
                entries.extend(preview_run.as_ref().map(|p| preview_entry(p, 0)));
                placed = true;
            } else if p == at {
                let k = (*inner).min(run.len());
                let byte = run
                    .text
                    .char_indices()
                    .nth(k)
                    .map_or(run.text.len(), |(b, _)| b);
                if byte > 0 {
                    entries.push(Entry {
                        at: *at,
                        text: &run.text[..byte],
                        inner: 0,
                        preview: false,
                        look: run,
                    });
                }
                entries.extend(preview_run.as_ref().map(|p| preview_entry(p, k)));
                if byte < run.text.len() {
                    entries.push(Entry {
                        at: *at,
                        text: &run.text[byte..],
                        inner: k,
                        preview: false,
                        look: run,
                    });
                }
                placed = true;
                continue;
            }
        }
        entries.push(Entry {
            at: *at,
            text: &run.text,
            inner: 0,
            preview: false,
            look: run,
        });
    }
    if !placed {
        entries.extend(preview_run.as_ref().map(|p| preview_entry(p, 0)));
    }
    let shift = |i: usize| -> usize {
        i + entries
            .iter()
            .take_while(|entry| entry.at <= i)
            .map(|entry| entry.text.chars().count())
            .sum::<usize>()
    };
    let mut drawn = Vec::with_capacity(entries.len());
    let mut out =
        String::with_capacity(text.len() + entries.iter().map(|e| e.text.len()).sum::<usize>());
    let char_bytes: Vec<usize> = text
        .char_indices()
        .map(|(b, _)| b)
        .chain([text.len()])
        .collect();
    let mut before = 0usize;
    let mut cuts: Vec<(usize, &Entry<'_>)> = Vec::with_capacity(entries.len());
    let mut added = 0usize;
    for entry in &entries {
        let byte = char_bytes[entry.at.min(char_bytes.len() - 1)];
        out.push_str(&text[before..byte]);
        out.push_str(entry.text);
        before = byte;
        cuts.push((byte, entry));
        let len = entry.text.chars().count();
        drawn.push(LaidOutDrawn {
            offset: entry.at,
            start: entry.at + added,
            len,
            text: entry.text.to_owned(),
            inner: entry.inner,
            preview: entry.preview,
        });
        added += len;
    }
    out.push_str(&text[before..]);

    let mut laid_runs: Vec<StyledRun> = Vec::with_capacity(styled.len() + 2 * entries.len());
    let push_entry = |laid_runs: &mut Vec<StyledRun>, entry: &Entry<'_>| {
        let n = entry.text.chars().count();
        let bytes_at: Vec<usize> = entry
            .text
            .char_indices()
            .map(|(b, _)| b)
            .chain([entry.text.len()])
            .collect();
        let first = if entry.preview { 0 } else { entry.inner };
        for (chars, marks) in entry.look.mark_pieces() {
            let a = chars.start.max(first);
            let b = chars.end.min(first + n);
            if b > a {
                let len = bytes_at[b - first] - bytes_at[a - first];
                laid_runs.push(style(len, marks, entry.look.color));
            }
        }
    };
    let mut cut = cuts.iter().peekable();
    let mut byte = 0usize;
    for run in styled {
        let end = byte + run.len;
        let mut from = byte;
        while let Some(&&(at, entry)) = cut.peek() {
            if at > end || (at == end && end != text.len()) {
                break;
            }
            if at > from {
                laid_runs.push(StyledRun {
                    len: at - from,
                    ..*run
                });
            }
            push_entry(&mut laid_runs, entry);
            from = at;
            cut.next();
        }
        if end > from {
            laid_runs.push(StyledRun {
                len: end - from,
                ..*run
            });
        }
        byte = end;
    }
    for &(_, entry) in cut {
        push_entry(&mut laid_runs, entry);
    }

    for atom in atoms.iter_mut() {
        atom.offset = shift(atom.offset);
    }
    for token in tokens.iter_mut() {
        token.offset = shift(token.offset);
        if let Some(node) = token.node.as_mut() {
            let close = node.end.saturating_sub(1);
            *node = shift(node.start)..shift(close) + 1;
        }
    }
    let hiding = BlockHiding {
        whole: hiding.whole,
        band: hiding.band.clone(),
        spans: hiding
            .spans
            .iter()
            .filter(|span| !span.is_empty())
            .map(|span| shift(span.start)..shift(span.end - 1) + 1)
            .collect(),
        inline: hiding
            .inline
            .iter()
            .map(|(at, placeholder)| (shift(*at), placeholder.clone()))
            .collect(),
    };
    Spliced {
        text: out,
        runs: laid_runs,
        hiding,
        drawn,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(len: usize) -> StyledRun {
        StyledRun::plain(len)
    }

    fn bold(len: usize, _: &BTreeSet<Mark>, _: Option<u32>) -> StyledRun {
        StyledRun {
            bold: true,
            ..plain(len)
        }
    }

    #[test]
    fn runs_are_spliced_at_their_gaps_with_styled_runs_of_their_own() {
        let runs = vec![
            (0, DrawnRun::new(10, "<")),
            (2, DrawnRun::new(12, "é·")),
            (4, DrawnRun::new(14, ">")),
        ];
        let hiding = BlockHiding {
            spans: std::iter::once(3..4).collect(),
            ..BlockHiding::default()
        };
        let out = splice(
            "abcd",
            &[plain(2), plain(2)],
            &mut [],
            &mut [],
            &hiding,
            &runs,
            None,
            bold,
        );
        assert_eq!(out.text, "<abé·cd>");
        let shape: Vec<(usize, bool)> = out.runs.iter().map(|r| (r.len, r.bold)).collect();
        assert_eq!(
            shape,
            vec![(1, true), (2, false), (4, true), (2, false), (1, true)]
        );
        assert_eq!(
            out.runs.iter().map(|r| r.len).sum::<usize>(),
            out.text.len()
        );
        assert_eq!(
            out.hiding.spans,
            vec![6..7],
            "d moved past three drawn characters"
        );
        let starts: Vec<(usize, usize, usize)> = out
            .drawn
            .iter()
            .map(|d| (d.offset, d.start, d.len))
            .collect();
        assert_eq!(starts, vec![(0, 0, 1), (2, 3, 2), (4, 7, 1)]);
    }

    fn italic(len: usize, _: &BTreeSet<Mark>, _: Option<u32>) -> StyledRun {
        StyledRun {
            italic: true,
            ..plain(len)
        }
    }

    #[test]
    fn a_runs_spans_are_styled_runs_of_their_own() {
        let em = || std::iter::once(Mark::flag("italic"));
        let run = DrawnRun::new(10, "Ab Cdé fg").with_spans([
            crate::engine::drawn::DrawnSpan::new(3, []),
            crate::engine::drawn::DrawnSpan::new(4, em()),
        ]);
        let by_marks = |len: usize, marks: &BTreeSet<Mark>, _: Option<u32>| StyledRun {
            italic: marks.iter().any(|m| m.name == "italic"),
            ..plain(len)
        };
        let out = splice(
            "xy",
            &[plain(2)],
            &mut [],
            &mut [],
            &BlockHiding::default(),
            &[(1, run.clone())],
            None,
            by_marks,
        );
        assert_eq!(out.text, "xAb Cdé fgy");
        let shape: Vec<(usize, bool)> = out.runs.iter().map(|r| (r.len, r.italic)).collect();
        assert_eq!(
            shape,
            vec![(1, false), (3, false), (5, true), (2, false), (1, false)]
        );
        let preview = (
            1,
            DrawnPreview::new(crate::engine::drawn::TextEnd::new(10, 5), "!"),
        );
        let out = splice(
            "xy",
            &[plain(2)],
            &mut [],
            &mut [],
            &BlockHiding::default(),
            &[(1, run)],
            Some(&preview),
            by_marks,
        );
        assert_eq!(out.text, "xAb Cd!é fgy");
        let shape: Vec<(usize, bool)> = out.runs.iter().map(|r| (r.len, r.italic)).collect();
        assert_eq!(
            shape,
            vec![
                (1, false),
                (3, false),
                (2, true),
                (1, false),
                (3, true),
                (2, false),
                (1, false)
            ]
        );
    }

    const PREVIEW_INK: u32 = 0x0102_03ff;

    #[test]
    fn a_preview_is_spliced_at_its_place_cutting_a_run() {
        use crate::engine::drawn::TextEnd;
        let runs = vec![(2, DrawnRun::new(12, "XYZ"))];
        let style = |len: usize, marks: &BTreeSet<Mark>, color: Option<u32>| {
            if color == Some(PREVIEW_INK) {
                italic(len, marks, color)
            } else {
                bold(len, marks, color)
            }
        };
        let cases = [
            (
                (2, 1),
                "abX<p>YZcd",
                vec![(2, 2, 1, 0, false), (2, 3, 3, 1, true), (2, 6, 2, 1, false)],
            ),
            (
                (2, 0),
                "ab<p>XYZcd",
                vec![(2, 2, 3, 0, true), (2, 5, 3, 0, false)],
            ),
            (
                (2, 3),
                "abXYZ<p>cd",
                vec![(2, 2, 3, 0, false), (2, 5, 3, 3, true)],
            ),
            (
                (1, 0),
                "a<p>bXYZcd",
                vec![(1, 1, 3, 0, true), (2, 5, 3, 0, false)],
            ),
            (
                (4, 0),
                "abXYZcd<p>",
                vec![(2, 2, 3, 0, false), (4, 7, 3, 0, true)],
            ),
        ];
        for ((at, inner), text, entries) in cases {
            let preview = (
                at,
                crate::engine::drawn::DrawnPreview::new(TextEnd::new(10 + at, inner), "<p>")
                    .with_color(PREVIEW_INK),
            );
            let out = splice(
                "abcd",
                &[plain(4)],
                &mut [],
                &mut [],
                &BlockHiding::default(),
                &runs,
                Some(&preview),
                style,
            );
            assert_eq!(out.text, text);
            let got: Vec<(usize, usize, usize, usize, bool)> = out
                .drawn
                .iter()
                .map(|d| (d.offset, d.start, d.len, d.inner, d.preview))
                .collect();
            assert_eq!(got, entries, "{text}");
            assert_eq!(
                out.runs.iter().map(|r| r.len).sum::<usize>(),
                out.text.len()
            );
            let italic: Vec<usize> = out
                .runs
                .iter()
                .filter(|r| r.italic)
                .map(|r| r.len)
                .collect();
            assert_eq!(italic, vec![3], "the preview's own look: {text}");
        }
    }

    #[test]
    fn a_run_in_an_empty_block_is_its_only_text() {
        let runs = vec![(0, DrawnRun::new(1, "hint"))];
        let out = splice(
            "",
            &[],
            &mut [],
            &mut [],
            &BlockHiding::default(),
            &runs,
            None,
            bold,
        );
        assert_eq!(out.text, "hint");
        assert_eq!(out.runs.len(), 1);
        assert_eq!(out.runs[0].len, 4);
    }
}
