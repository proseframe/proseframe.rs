use crate::view::alignment::{ALIGNMENTS, laid_in};
use crate::view::proptest_config as props;
use crate::view::right_to_left::cell;
use crate::view::view_rig::docs::document_of;
use crate::view::view_rig::{SHAPER, typography};
use crate::view::wrap::{Counting, blocks};

use proptest::prelude::*;
use proseframe::adapter::front_end::row_glyphs;
use proseframe::extension::layout::{Affinity, DocumentLayout};
use proseframe::model::{
    BlockType, Document, Mark, MarkSpec, Range, Schema, TextDirection, builtin,
};
use proseframe::view::look::Look;
use proseframe::view::test_host::TestHost;
use proseframe::view::typography::{Hyphens, TextCase, TextSpacing, Typography};
use unicode_segmentation::UnicodeSegmentation;

const SLACK: f32 = 0.01;
const CASES: [TextCase; 4] = [
    TextCase::None,
    TextCase::Upper,
    TextCase::Lower,
    TextCase::Capitalize,
];
const DIRECTIONS: [TextDirection; 3] =
    [TextDirection::Auto, TextDirection::Ltr, TextDirection::Rtl];

fn word() -> impl Strategy<Value = String> {
    prop_oneof![
        5 => "[a-zA-Z]{1,8}",
        2 => "[a-z]{0,3}(ß|ﬁ|ﬂ|ŉ|ǆ|İ)[a-z]{0,3}",
        2 => "[α-ωΑ-Ω]{1,6}",
        1 => "ΟΔΟΣ|ὈΔΥΣΣΕΎΣ|σοφός",
        1 => "[a-z](\u{301}|\u{308}|\u{323}\u{302})[a-z]{0,4}",
        2 => "[\u{0627}-\u{063A}]{1,6}",
        1 => "[0-9]{1,4}",
        1 => "[.,!?()'\\-]",
    ]
}

pub(super) fn text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![8 => word(), 3 => Just(" ".to_owned()), 1 => Just("\n".to_owned())],
        0..24,
    )
    .prop_map(|pieces| pieces.concat())
}

fn titled(c: char) -> String {
    match c {
        'ß' => "Ss".to_owned(),
        'ﬁ' => "Fi".to_owned(),
        'ﬂ' => "Fl".to_owned(),
        'ǆ' => "ǅ".to_owned(),
        _ => c.to_uppercase().collect(),
    }
}

fn shown(text: &str, case: TextCase) -> String {
    match case {
        TextCase::None => text.to_owned(),
        TextCase::Upper => text.to_uppercase(),
        TextCase::Lower => text.to_lowercase(),
        TextCase::Capitalize => text
            .split_word_bounds()
            .map(|word| {
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) if first.is_lowercase() => titled(first) + chars.as_str(),
                    _ => word.to_owned(),
                }
            })
            .collect(),
    }
}

fn cased(body: TextCase, headings: [TextCase; 6]) -> Typography {
    let mut t = typography();
    t.heading_sizes = [20.0, 15.0, 12.0, 11.0, 10.0, 9.0];
    t.heading_line_heights = [30.0, 24.0, 20.0, 20.0, 16.0, 14.0];
    t.body_case = body;
    t.heading_case = headings;
    t
}

fn case_of(t: &Typography, doc: &Document, block: usize) -> TextCase {
    let info = doc.block(block).unwrap().block;
    match info.int_attr("level") {
        Some(level) if info.type_name == builtin::HEADING => {
            t.heading_case[level.clamp(1, 6).unsigned_abs() as usize - 1]
        }
        _ => t.body_case,
    }
}

fn directed(mut doc: Document, direction: TextDirection) -> Document {
    for block in 0..doc.block_count() {
        let info = doc.block(block).unwrap().block;
        if direction != TextDirection::Auto {
            doc.set_block_type(block, info.with_attr(builtin::DIR, direction))
                .unwrap();
        }
    }
    doc.take_changes();
    doc
}

fn each_glyph_paints_in_its_characters_cell_and_no_hit_lands_inside_it(
    layout: &mut DocumentLayout,
    doc: &Document,
    t: &Typography,
) -> Result<(), String> {
    for block in 0..doc.block_count() {
        let case = case_of(t, doc, block);
        let first = doc.block(block).unwrap().range.start + 1;
        let laid = layout.ensure_block(doc, block, &SHAPER).clone();
        let chars: Vec<char> = laid.text.chars().collect();
        let place = layout.block_place(block);
        let top = layout.block_top(block);
        let char_of = |byte: usize| laid.text[..byte].chars().count();
        for frag in &laid.fragments {
            let mut drawn = vec![0usize; chars.len()];
            for glyph in row_glyphs(&laid, top, frag.row) {
                let c = char_of(glyph.byte_index);
                if !frag.char_range.contains(&c) {
                    return Err(format!(
                        "block {block} row {} paints a glyph of character {c}, outside {:?}",
                        frag.row, frag.char_range
                    ));
                }
                let inner = drawn[c] > 0;
                drawn[c] += 1;
                let (left, right) = cell(layout, doc, first + c);
                let (left, right) = (place.x + left, place.x + right);
                if glyph.x < left - SLACK || glyph.x >= right - SLACK {
                    return Err(format!(
                        "block {block}: a glyph of {:?} paints at {}, outside its cell {left}..{right}",
                        chars[c], glyph.x
                    ));
                }
                if inner {
                    let row =
                        layout.bounds_for_caret(doc, first + c, Affinity::Downstream, &SHAPER);
                    let (hit, _) = layout.hit_test(doc, glyph.x, row.y + row.height / 2.0, &SHAPER);
                    if hit != first + c && hit != first + c + 1 {
                        return Err(format!(
                            "block {block}: a click inside what {:?} is drawn as, at {}, lands at {hit}",
                            chars[c], glyph.x
                        ));
                    }
                }
            }
            for c in frag.char_range.clone() {
                let want = if chars[c].is_whitespace() {
                    drawn[c]
                } else {
                    shown_count(&laid.text, &chars, c, case)
                };
                if drawn[c] != want {
                    return Err(format!(
                        "block {block} row {}: {:?} paints {} glyphs, not {want}",
                        frag.row, chars[c], drawn[c]
                    ));
                }
            }
        }
    }
    Ok(())
}

fn shown_count(text: &str, chars: &[char], c: usize, case: TextCase) -> usize {
    let starts: Vec<usize> = text
        .split_word_bound_indices()
        .map(|(byte, _)| text[..byte].chars().count())
        .collect();
    match case {
        TextCase::None => 1,
        TextCase::Upper => chars[c].to_uppercase().count(),
        TextCase::Lower => chars[c].to_lowercase().count(),
        TextCase::Capitalize if starts.contains(&c) && chars[c].is_lowercase() => {
            titled(chars[c]).chars().count()
        }
        TextCase::Capitalize => 1,
    }
}

proptest! {
    #![proptest_config(props::config(96))]

    #[test]
    fn the_shaper_sees_the_text_in_its_case_and_the_document_copy_and_the_accessibility_tree_keep_it_as_typed(
        texts in prop::collection::vec(text(), 1..4),
        levels in prop::collection::vec(0u8..7, 1..4),
        body in 0usize..4,
        headings in prop::array::uniform6(0usize..4),
    ) {
        let doc = blocks(&texts, &levels, ALIGNMENTS[0]);
        let t = cased(CASES[body], headings.map(|h| CASES[h]));
        let shaper = Counting::default();
        let mut layout = DocumentLayout::new(t.clone());
        layout.set_width(100_000.0);
        layout.sync(&doc);
        for (block, typed) in texts.iter().enumerate() {
            shaper.texts.borrow_mut().clear();
            layout.ensure_block(&doc, block, &shaper);
            let want = shown(typed, case_of(&t, &doc, block));
            if !typed.is_empty() {
                prop_assert_eq!(&shaper.texts.borrow()[0], &want, "block {} of {:?}", block, typed);
            }
            prop_assert_eq!(&doc.block_text(block).unwrap(), typed);
            prop_assert_eq!(&layout.block_layout(block).unwrap().text, typed);
        }
        let mut t = t;
        t.padding = 0.0;
        let mut host = TestHost::with(doc, t, SHAPER);
        let read: String = host.a11y_snapshot().runs.iter().map(|run| run.value.as_str()).collect();
        prop_assert_eq!(read.replace('\n', ""), texts.concat().replace('\n', ""));
        let end = host.block_start(texts.len() - 1).unwrap() + texts.last().unwrap().chars().count();
        host.select(1, end);
        let copied = host.key("cmd-c").clipboard.unwrap_or_default();
        prop_assert!(copied == texts.join("\n") || copied == texts.join("\n\n"), "{:?} of {:?}", copied, texts);
    }

    #[test]
    fn text_in_any_case_paints_each_glyph_in_its_characters_cell_and_keeps_room_between_a_graphemes_carets(
        texts in prop::collection::vec(text(), 1..4),
        levels in prop::collection::vec(0u8..4, 1..4),
        width in 30.0f32..400.0,
        body in 0usize..4,
        headings in prop::array::uniform6(0usize..4),
        direction in 0usize..3,
        alignment in 0usize..5,
        letter in prop_oneof![Just(0.0f32), -0.05f32..0.3],
        small in prop::option::of((any::<prop::sample::Index>(), any::<prop::sample::Index>())),
    ) {
        let mut doc = directed(blocks(&texts, &levels, ALIGNMENTS[alignment]), DIRECTIONS[direction]);
        if let Some((a, b)) = small {
            let range = doc.block(a.index(doc.block_count())).unwrap().range;
            let at = |i: prop::sample::Index| (range.start + 1 + i.index(range.len())).min(range.end - 1);
            let (a, b) = (at(a), at(b));
            if a != b {
                doc.set_mark(Range::new(a.min(b), a.max(b)), &Mark::flag(builtin::SMALL_CAPS), true).unwrap();
            }
            doc.take_changes();
        }
        let mut t = cased(CASES[body], headings.map(|h| CASES[h]));
        t.justify_stretch_limit = f32::INFINITY;
        t.body_spacing = TextSpacing { letter, word: 0.0 };
        let mut layout = laid_in(&doc, width, t.clone());
        each_glyph_paints_in_its_characters_cell_and_no_hit_lands_inside_it(&mut layout, &doc, &t)
            .map_err(TestCaseError::fail)?;
        for block in 0..doc.block_count() {
            let first = doc.block(block).unwrap().range.start + 1;
            let typed = doc.block_text(block).unwrap();
            let mut at = 0;
            for grapheme in typed.graphemes(true) {
                let next = at + grapheme.chars().count();
                if grapheme.chars().all(char::is_whitespace) {
                    at = next;
                    continue;
                }
                let from = layout.bounds_for_caret(&doc, first + at, Affinity::Downstream, &SHAPER);
                let to = layout.bounds_for_caret(&doc, first + next, Affinity::Upstream, &SHAPER);
                prop_assert!(
                    (from.y - to.y).abs() > SLACK || (from.x - to.x).abs() > SLACK,
                    "block {} grapheme {:?} at {} has no room between its carets",
                    block, grapheme, at
                );
                at = next;
            }
        }
    }

    #[test]
    fn a_word_in_capitals_breaks_with_a_hyphen_or_a_cut_only_between_the_characters_typed(
        words in prop::collection::vec("([a-z]{0,3}ß){1,4}[a-z]{0,3}\u{ad}?[a-zß]{2,6}", 1..8),
        width in 30.0f32..200.0,
        mode in prop_oneof![Just(Hyphens::Manual), Just(Hyphens::Auto)],
    ) {
        let text = words.join(" ");
        let doc = blocks(std::slice::from_ref(&text), &[0], ALIGNMENTS[0]);
        let mut t = cased(TextCase::Upper, [TextCase::None; 6]);
        t.body_hyphenation.mode = mode;
        let laid_out = laid_in(&doc, width, t);
        let laid = laid_out.block_layout(0).unwrap();
        let chars: Vec<char> = laid.text.chars().collect();
        for frag in &laid.fragments {
            let glyphs: Vec<_> = row_glyphs(laid, 0.0, frag.row).collect();
            let want: usize = chars[frag.char_range.clone()]
                .iter()
                .filter(|c| **c != '\u{ad}')
                .map(|c| c.to_uppercase().count())
                .sum();
            let end = laid.text_x + frag.xs.last().unwrap();
            let past_end = glyphs.iter().filter(|g| g.x >= end - SLACK).count();
            prop_assert!(
                glyphs.len() == want || (glyphs.len() == want + 1 && past_end == 1),
                "row {} of {:?} paints {} glyphs for {:?}",
                frag.row, text, glyphs.len(), &chars[frag.char_range.clone()]
            );
        }
    }
}

#[test]
fn a_marks_look_draws_its_own_letters_in_its_case_and_the_look_of_higher_rank_wins() {
    let mut schema = Schema::builtin();
    for name in ["label", "kept", "quiet"] {
        schema.add_mark(MarkSpec::flag(name)).unwrap();
    }
    let paragraph = "Straße und straße";
    let heading = "Straße und straße";
    let mut doc = document_of(
        schema,
        &[
            (BlockType::Paragraph, paragraph),
            (BlockType::heading(2).unwrap(), heading),
        ],
    );
    let second = doc.block(1).unwrap().range.start + 1;
    for (name, from, to) in [
        ("label", 1, 7),
        ("label", 12, 18),
        ("quiet", 15, 18),
        ("kept", second + 7, second + 10),
    ] {
        doc.set_mark(Range::new(from, to), &Mark::flag(name), true)
            .unwrap();
    }
    doc.take_changes();
    let mut t = cased(TextCase::None, [TextCase::Upper; 6]);
    t.heading_sizes = [10.0; 6];
    let mut layout = DocumentLayout::new(t);
    layout.set_mark_look("label", Look::drawn().case(TextCase::Upper));
    layout.set_mark_look("quiet", Look::drawn().case(TextCase::Lower).rank(1));
    layout.set_mark_look("kept", Look::drawn().case(TextCase::None));
    layout.set_width(100_000.0);
    layout.sync(&doc);
    let shaper = Counting::default();
    let mut shaped = Vec::new();
    for block in 0..2 {
        shaper.texts.borrow_mut().clear();
        layout.ensure_block(&doc, block, &shaper);
        shaped.push(shaper.texts.borrow()[0].clone());
    }
    assert_eq!(shaped, ["STRASSE und STRaße", "STRASSE und STRASSE"]);
    assert_eq!(doc.block_text(0).unwrap(), paragraph);
}
