use std::ops::Range as StdRange;

use crate::engine::{Applied, Command, Editor, Granularity, Outcome, Selection};
use crate::model::{Range, Result};

use crate::view::layout::DocumentLayout;

crate::model::pub_for_internals_item! {
    pub fn caret_block(editor: &Editor, layout: &DocumentLayout) -> (usize, usize, String) {
        let head = editor.selection().head();
        let (block, _) = layout.locate_position(head);
        let start = layout.block_start(block);
        let text = editor.document().block_text(block).unwrap_or_default();
        (block, start, text)
    }
}

crate::model::pub_for_internals_item! {
    pub fn utf16_to_char(text: &str, offset: usize) -> usize {
        let mut chars = 0;
        let mut units = 0;
        for c in text.chars() {
            if units >= offset {
                break;
            }
            units += c.len_utf16();
            chars += 1;
        }
        chars
    }
}

/// How many UTF-16 code units the first `chars` characters of `text`
/// are.
pub fn char_to_utf16(text: &str, chars: usize) -> usize {
    text.chars().take(chars).map(char::len_utf16).sum()
}

crate::model::pub_for_internals_item! {
    pub fn doc_range(editor: &Editor, layout: &DocumentLayout, range_utf16: &StdRange<usize>) -> Range {
        let (_, start, text) = caret_block(editor, layout);
        let a = utf16_to_char(&text, range_utf16.start);
        let b = utf16_to_char(&text, range_utf16.end);
        Range::new(start + 1 + a.min(b), start + 1 + a.max(b))
    }
}

/// A document position as a UTF-16 offset in the caret's block.
pub fn utf16_of(editor: &Editor, layout: &DocumentLayout, pos: usize) -> usize {
    let (_, start, text) = caret_block(editor, layout);
    let chars = pos.saturating_sub(start + 1);
    char_to_utf16(&text, chars)
}

/// The text of a UTF-16 range of the caret's block, with the range
/// actually answered (clamped to the block, on character boundaries).
pub fn text_for_range(
    editor: &Editor,
    layout: &DocumentLayout,
    range_utf16: StdRange<usize>,
) -> (String, StdRange<usize>) {
    let (_, _, text) = caret_block(editor, layout);
    let a = utf16_to_char(&text, range_utf16.start);
    let b = utf16_to_char(&text, range_utf16.end).max(a);
    let chars: Vec<char> = text.chars().collect();
    let a = a.min(chars.len());
    let b = b.min(chars.len());
    let actual = char_to_utf16(&text, a)..char_to_utf16(&text, b);
    (chars[a..b].iter().collect(), actual)
}

crate::model::pub_for_internals_item! {
    pub fn reported_selection(editor: &Editor) -> Selection {
        let selection = editor.selection();
        if selection.visible() {
            selection
        } else {
            Selection::caret(selection.from())
        }
    }
}

/// The reported selection as a UTF-16 range of the caret's block, and
/// whether it runs backwards.
pub fn selected_range_utf16(editor: &Editor, layout: &DocumentLayout) -> (StdRange<usize>, bool) {
    let selection = reported_selection(editor);
    let start = utf16_of(editor, layout, selection.from());
    let end = utf16_of(editor, layout, selection.to());
    (start..end, selection.is_backward())
}

/// The rectangle the input method's candidate window goes by for
/// `range_utf16`, in document space: the first rectangle of the range, or
/// a caret's at its start for an empty one.
pub fn bounds_for_range(
    editor: &Editor,
    layout: &mut DocumentLayout,
    range_utf16: &StdRange<usize>,
    shaper: &dyn crate::view::shaper::Shaper,
) -> crate::view::layout::Rect {
    if !editor.is_composing() && editor.is_collapsed() {
        let head = editor.selection().head_end();
        if head.inner > 0 && *range_utf16 == selected_range_utf16(editor, layout).0 {
            return layout.bounds_for_caret_at(
                editor.document(),
                head,
                crate::view::layout::Affinity::Downstream,
                shaper,
            );
        }
    }
    let range = doc_range(editor, layout, range_utf16);
    let rects = layout.rects_for_range(editor.document(), range, shaper);
    match rects.first() {
        Some(first) => *first,
        None => layout.bounds_for_position(editor.document(), range.start, shaper),
    }
}

/// The marked (composing) range as UTF-16 offsets in the caret's block,
/// or `None` when nothing is composing.
pub fn marked_range_utf16(editor: &Editor, layout: &DocumentLayout) -> Option<StdRange<usize>> {
    let range = editor.composition_range()?;
    Some(utf16_of(editor, layout, range.start)..utf16_of(editor, layout, range.end))
}

fn sync(editor: &Editor, layout: &mut DocumentLayout) {
    layout.sync(editor.document());
}

/// Text arriving from the input method (typing, a dead key's composed
/// character, an IME commit), optionally replacing a UTF-16 range of the
/// caret's block.
///
/// # Errors
///
/// The engine's or the store's error, after the layout was brought up to date with whatever
/// happened.
pub fn insert_text(
    editor: &mut Editor,
    layout: &mut DocumentLayout,
    range_utf16: Option<StdRange<usize>>,
    text: &str,
) -> Result<Outcome> {
    let joins = range_utf16.is_none() && editor.commit_may_join();
    let outcome = if joins {
        let chars = text.chars().count();
        editor
            .resume_composition()
            .and_then(|_| editor.update_composition(text, chars))
            .and_then(|_| editor.end_composition())
    } else if editor.is_composing() {
        let chars = text.chars().count();
        editor
            .update_composition(text, chars)
            .and_then(|_| editor.end_composition())
    } else {
        if let Some(range) = &range_utf16 {
            let range = doc_range(editor, layout, range);
            select_for_replacement(editor, range);
        }
        editor.execute(Command::InsertText(text.to_owned()))
    };
    sync(editor, layout);
    outcome
}

crate::model::pub_for_internals_item! {
    pub fn replace_and_mark(
        editor: &mut Editor,
        layout: &mut DocumentLayout,
        range_utf16: Option<StdRange<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<StdRange<usize>>,
    ) -> Result<Outcome> {
        if !editor.is_composing() && new_text.is_empty() && range_utf16.is_none() {
            return Ok(Outcome::Applied(Applied::default()));
        }
        if !editor.is_composing() {
            if let Some(range) = &range_utf16 {
                let range = doc_range(editor, layout, range);
                select_for_replacement(editor, range);
            }
            let begun = editor.begin_composition();
            sync(editor, layout);
            begun?;
        }
        let chars = new_text.chars().count();
        let caret = new_selected_range_utf16
            .map(|r| utf16_to_char(new_text, r.end))
            .unwrap_or(chars);
        let outcome = editor.update_composition(new_text, caret.min(chars));
        sync(editor, layout);
        outcome
    }
}

fn select_for_replacement(editor: &mut Editor, range: Range) {
    let (anchor, head) = editor.selection_ends();
    if (anchor.inner > 0 || head.inner > 0) && range == editor.range() {
        return;
    }
    let _ = editor.set_selection(Selection::new(range.start, range.end));
}

/// Remove `before` characters in front of the caret and `after`
/// characters behind it, as one edit, before the input method's own
/// text goes in.
///
/// # Errors
///
/// The engine's or the store's error, after the layout was brought up to date with whatever
/// happened.
pub fn delete_surrounding(
    editor: &mut Editor,
    layout: &mut DocumentLayout,
    before: usize,
    after: usize,
) -> Result<Option<Outcome>> {
    use crate::engine::drawn::DrawnEditKind;
    if before == 0 && after == 0 {
        return Ok(None);
    }
    let reached = if editor.is_collapsed() {
        let mut kinds = Vec::new();
        if before > 0 {
            kinds.push(DrawnEditKind::DeleteBackward);
        }
        if after > 0 {
            kinds.push(DrawnEditKind::DeleteForward);
        }
        editor.drawn_reached(&kinds)
    } else {
        Vec::new()
    };
    let outcome = editor.materializing(
        reached,
        |editor| {
            sync(editor, layout);
            let (_, start, text) = caret_block(editor, layout);
            let chars = text.chars().count();
            let head = editor.selection().head();
            let at = head.saturating_sub(start + 1).min(chars);
            let from = start + 1 + at.saturating_sub(before);
            let to = start + 1 + at.saturating_add(after).min(chars);
            if from >= to {
                return Ok(None);
            }
            let _ = editor.set_selection(Selection::new(from, to));
            editor
                .execute(Command::DeleteBackward(Granularity::Grapheme))
                .map(Some)
        },
        |outcome| matches!(outcome, Some(Outcome::Applied(_))),
        |rejection| Some(Outcome::Rejected(rejection)),
    );
    sync(editor, layout);
    let Some(outcome) = outcome? else {
        return Ok(None);
    };
    editor.let_next_commit_join();
    Ok(Some(outcome))
}

crate::model::pub_for_internals_item! {
    pub fn end_composition(editor: &mut Editor, layout: &mut DocumentLayout) -> Result<Outcome> {
        let outcome = editor.end_composition();
        sync(editor, layout);
        outcome
    }
}
