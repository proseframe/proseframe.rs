use std::borrow::Cow;

use crate::view::shaper::StyledRun;

pub(super) fn word_spaced<'a>(
    text: &str,
    runs: &'a [StyledRun],
    word: f32,
    placeholder: impl Fn(usize) -> bool,
    has_placeholders: bool,
) -> Cow<'a, [StyledRun]> {
    let plain_placeholders = !has_placeholders || runs.iter().all(|run| run.letter_spacing == 0.0);
    if word == 0.0 && plain_placeholders {
        return Cow::Borrowed(runs);
    }
    let mut out: Vec<StyledRun> = Vec::with_capacity(runs.len());
    let mut at = 0usize;
    for run in runs {
        let end = (at + run.len).min(text.len());
        if run.len == 0 {
            out.push(*run);
            continue;
        }
        for (offset, ch) in text[at..end].char_indices() {
            let byte = at + offset;
            let spacing = if placeholder(byte) {
                0.0
            } else if ch == ' ' && !run.code {
                run.letter_spacing + word
            } else {
                run.letter_spacing
            };
            let piece = StyledRun {
                len: ch.len_utf8(),
                letter_spacing: spacing,
                ..*run
            };
            match out.last_mut() {
                Some(last)
                    if last.len > 0
                        && StyledRun {
                            len: piece.len,
                            ..*last
                        } == piece =>
                {
                    last.len += piece.len;
                }
                _ => out.push(piece),
            }
        }
        if at + run.len > end {
            out.push(StyledRun {
                len: at + run.len - end,
                ..*run
            });
        }
        at += run.len;
    }
    Cow::Owned(out)
}
