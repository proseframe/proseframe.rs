use std::ops::Range as StdRange;

use crate::engine::{Applied, Command, Editor, Granularity, Outcome, Selection};
use crate::model::{Range, Result};

use crate::view::layout::DocumentLayout;

crate::model::pub_for_internals_item! {
    /// The block the caret is in: its index, the position of its marker and
    /// its text. Everything below is an offset into that text.
    pub fn caret_block(editor: &Editor, layout: &DocumentLayout) -> (usize, usize, String) {
        let head = editor.selection().head();
        let (block, _) = layout.locate_position(head);
        let start = layout.block_start(block);
        let text = editor.document().block_text(block).unwrap_or_default();
        (block, start, text)
    }
}

crate::model::pub_for_internals_item! {
    /// How many characters of `text` the first `offset` UTF-16 code units
    /// cover.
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
    /// A UTF-16 range in the caret's block as a document range. Either order
    /// of ends is accepted, as the platforms send.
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
    /// The selection accessibility and the input method are told about.
    ///
    /// A text selection as it is. A selection that is not `visible`
    /// (`Selection::visible`: a node, cells, everything) is reported
    /// **collapsed at its start**: the platform has no way to say "this
    /// node is selected", and reporting the range would have it draw a
    /// text selection the view does not show. The start is the node's
    /// position, or the head cell's content (a cell selection's first
    /// range is the head cell's, `prosemirror-tables` `cellselection.ts:
    /// 64-81`), which is where a keystroke over the selection lands.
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
/// a caret's at its start for an empty one. With nothing marked, the
/// selection as the input method was told it while the caret stands among
/// drawn text or after a drawn run ([`crate::engine::drawn`]) is where the
/// caret is drawn, which a UTF-16 range cannot say: the input method sees
/// only document text. What a front end whose protocol asks for a range's
/// bounds (GPUI's `bounds_for_range`, AppKit's
/// `firstRectForCharacterRange:`) answers; add the placed origin for the
/// adapter's coordinates.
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
/// caret's block. The layout is brought up to date with whatever
/// happened; the outcome, or the engine's error, is returned so the
/// caller can do its own bookkeeping.
///
/// While composing this is the **commit**: the marked text is replaced
/// and the session closed, so the whole session is one undo entry, and
/// both calls' change records reach the layout (see the module
/// documentation).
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
    /// Marked text: open the composition if none is open (replacing
    /// `range_utf16` of the caret's block first, as the platform asks), then
    /// set what is marked and where the caret sits inside it.
    ///
    /// An **empty** `new_text` means the input method gave up on the
    /// session; the caller ends it with [`end_composition`] *after* doing
    /// its bookkeeping on the outcome returned here. With no session open and
    /// no range to replace, an empty `new_text` is nothing (an input method
    /// clearing a preedit it never sent): it neither opens a session nor
    /// touches the selection.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, after the layout was brought up to date with whatever
    /// happened.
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
/// IBus and Wayland's `text-input-v3` correct text this way: rather
/// than replacing a range they name, they ask for the neighborhood of
/// the caret to be deleted and then commit what should be there. The
/// counts are **characters**, not bytes and not UTF-16 code units: what
/// IBus sends and what egui hands on. `text-input-v3` itself counts
/// UTF-8 bytes, so an adapter speaking the protocol directly converts
/// them first, or deletes too much non-ASCII text.
///
/// Clamped to the block the caret is in: a composition never spans
/// blocks, and an input method that asks for more than is there means
/// "as much as there is". A request for nothing on either side does
/// nothing, and answers `None`.
///
/// The commit that follows immediately joins this edit's undo entry,
/// because the deletion and the text that replaces it are one
/// correction ([`insert_text`]).
///
/// A caret at a drawn run (`crate::engine::drawn`) whose characters are
/// on a side the deletion reaches asks the run's provider first, which may
/// store them; the deletion then counts the stored characters, in the
/// same undo entry.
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
    /// Close the composition and bring the layout up to date with it.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, after the layout was brought up to date with whatever
    /// happened.
    pub fn end_composition(editor: &mut Editor, layout: &mut DocumentLayout) -> Result<Outcome> {
        let outcome = editor.end_composition();
        sync(editor, layout);
        outcome
    }
}
