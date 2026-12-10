use crate::view::proptest_config as props;
use crate::view::view_rig::docs::document;
use crate::view::view_rig::{SHAPER, typography};

use proptest::prelude::*;
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::{AttrValue, Block, BlockType, Document, ListMarker, builtin};
use proseframe::view::test_host::TestHost;

const NUMBERS: [ListMarker; 5] = [
    ListMarker::Decimal,
    ListMarker::LowerAlpha,
    ListMarker::UpperAlpha,
    ListMarker::LowerRoman,
    ListMarker::UpperRoman,
];

const BULLETS: [ListMarker; 3] = [ListMarker::Disc, ListMarker::Circle, ListMarker::Square];

#[derive(Clone, Debug)]
pub(crate) enum Entry {
    Paragraph,
    Item {
        numbered: bool,
        depth: u8,
        start: Option<u32>,
        continued: bool,
        marker: Option<ListMarker>,
    },
}

impl Entry {
    fn block(&self, above: &[String]) -> Block {
        match *self {
            Entry::Paragraph => Block::from(BlockType::Paragraph),
            Entry::Item {
                numbered,
                depth,
                start,
                continued,
                marker,
            } => {
                let kind = if numbered {
                    BlockType::ordered(depth)
                } else {
                    BlockType::bullet(depth)
                };
                let mut block = Block::from(kind);
                block.parents = above[..usize::from(depth)].to_vec();
                if let Some(marker) = marker {
                    block = block.with_attr(builtin::MARKER, marker);
                }
                if numbered && let Some(start) = start {
                    block = block.with_attr(builtin::START, i64::from(start));
                }
                if numbered && continued {
                    block = block.with_attr(builtin::CONTINUE, AttrValue::Bool(true));
                }
                block
            }
        }
    }
}

pub(crate) fn entry() -> impl Strategy<Value = Entry> {
    prop_oneof![
        1 => Just(Entry::Paragraph),
        4 => (
            any::<bool>(),
            0u8..4,
            prop::option::weighted(0.2, prop_oneof![0u32..30, 0u32..5000]),
            prop::bool::weighted(0.3),
            prop::option::weighted(0.3, 0usize..5),
        )
            .prop_map(|(numbered, depth, start, continued, marker)| Entry::Item {
                numbered,
                depth,
                start,
                continued,
                marker: marker.map(|m| if numbered { NUMBERS[m] } else { BULLETS[m % 3] }),
            }),
    ]
}

pub(crate) fn nested(entries: Vec<Entry>) -> Vec<Entry> {
    let mut deepest = 0u8;
    entries
        .into_iter()
        .map(|entry| match entry {
            Entry::Paragraph => {
                deepest = 0;
                Entry::Paragraph
            }
            Entry::Item {
                numbered,
                depth,
                start,
                continued,
                marker,
            } => {
                let depth = depth.min(deepest);
                deepest = depth + 1;
                Entry::Item {
                    numbered,
                    depth,
                    start,
                    continued,
                    marker,
                }
            }
        })
        .collect()
}

pub(crate) fn entries(len: std::ops::Range<usize>) -> impl Strategy<Value = Vec<Entry>> {
    prop::collection::vec(entry(), len).prop_map(nested)
}

fn blocks_of(entries: &[Entry]) -> Vec<Block> {
    let mut above: Vec<String> = Vec::new();
    entries
        .iter()
        .map(|entry| {
            let block = entry.block(&above);
            above = block.parents.clone();
            above.push(block.type_name.clone());
            block
        })
        .collect()
}

pub(crate) fn listed(entries: &[Entry]) -> Document {
    let blocks: Vec<(Block, String)> = blocks_of(entries)
        .into_iter()
        .enumerate()
        .map(|(i, block)| (block, format!("item {i}")))
        .collect();
    let blocks: Vec<(Block, &str)> = blocks
        .iter()
        .map(|(b, t)| (b.clone(), t.as_str()))
        .collect();
    document(&blocks)
}

pub(super) fn expected_numbers(entries: &[Entry]) -> Vec<u32> {
    let mut numbers: Vec<u32> = Vec::with_capacity(entries.len());
    for (i, entry) in entries.iter().enumerate() {
        let Entry::Item {
            numbered,
            depth,
            start,
            continued,
            ..
        } = *entry
        else {
            numbers.push(0);
            continue;
        };
        if numbered && let Some(start) = start {
            numbers.push(start);
            continue;
        }
        let mut before = None;
        for j in (0..i).rev() {
            match entries[j] {
                Entry::Item { depth: other, .. } if other > depth => continue,
                Entry::Item {
                    depth: other,
                    numbered: kind,
                    ..
                } if other == depth && kind == numbered => before = Some(numbers[j]),
                _ => {}
            }
            break;
        }
        let number = match before {
            Some(number) => number.saturating_add(1),
            None if numbered && continued => (0..i)
                .rev()
                .find(|&j| {
                    matches!(entries[j], Entry::Item { numbered: true, depth: other, .. } if other == depth)
                })
                .map_or(1, |j| numbers[j].saturating_add(1)),
            None => 1,
        };
        numbers.push(number);
    }
    numbers
}

fn style_for(entry: &Entry) -> Option<ListMarker> {
    let Entry::Item {
        numbered,
        depth,
        marker,
        ..
    } = *entry
    else {
        return None;
    };
    let cycle = if numbered {
        [
            ListMarker::Decimal,
            ListMarker::LowerAlpha,
            ListMarker::LowerRoman,
        ]
    } else {
        BULLETS
    };
    Some(marker.unwrap_or(cycle[usize::from(depth) % 3]))
}

fn roman_by_digits(number: u32) -> String {
    const ONES: [&str; 10] = ["", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX"];
    const TENS: [&str; 10] = ["", "X", "XX", "XXX", "XL", "L", "LX", "LXX", "LXXX", "XC"];
    const HUNDREDS: [&str; 10] = ["", "C", "CC", "CCC", "CD", "D", "DC", "DCC", "DCCC", "CM"];
    let digit = |place: u32| (number / place % 10) as usize;
    format!(
        "{}{}{}{}",
        "M".repeat((number / 1000) as usize),
        HUNDREDS[digit(100)],
        TENS[digit(10)],
        ONES[digit(1)]
    )
}

fn alphabetic_value(letters: &str, first: char) -> Option<u32> {
    letters.chars().try_fold(0u32, |value, letter| {
        let place = u32::from(letter).checked_sub(u32::from(first))?;
        (place < 26).then(|| value * 26 + place + 1)
    })
}

pub(super) fn shows(marker: ListMarker, number: u32, text: &str) -> bool {
    let Some(body) = text.strip_suffix('.') else {
        return match marker {
            ListMarker::Disc => text == "\u{2022}",
            ListMarker::Circle => text == "\u{25E6}",
            ListMarker::Square => text == "\u{25AA}",
            _ => false,
        };
    };
    let decimal = body == number.to_string();
    match marker {
        ListMarker::LowerAlpha if number > 0 => alphabetic_value(body, 'a') == Some(number),
        ListMarker::UpperAlpha if number > 0 => alphabetic_value(body, 'A') == Some(number),
        ListMarker::LowerRoman if (1..=3999).contains(&number) => {
            body == roman_by_digits(number).to_lowercase()
        }
        ListMarker::UpperRoman if (1..=3999).contains(&number) => body == roman_by_digits(number),
        ListMarker::Disc | ListMarker::Circle | ListMarker::Square => false,
        _ => decimal,
    }
}

pub(super) fn markers(layout: &mut DocumentLayout, doc: &Document) -> Vec<Option<String>> {
    (0..doc.block_count())
        .map(|i| {
            layout
                .ensure_block(doc, i, &SHAPER)
                .marker
                .as_ref()
                .map(|m| m.text.clone())
        })
        .collect()
}

fn laid(doc: &Document) -> DocumentLayout {
    let mut layout = DocumentLayout::new(typography());
    layout.set_width(400.0);
    layout.sync(doc);
    layout
}

proptest! {
    #![proptest_config(props::config(128))]

    #[test]
    fn each_item_counts_on_from_its_list_restarts_after_a_break_and_continues_where_it_says(
        entries in entries(1..24),
    ) {
        let doc = listed(&entries);
        let shown = markers(&mut laid(&doc), &doc);
        let numbers = expected_numbers(&entries);
        for (i, entry) in entries.iter().enumerate() {
            match style_for(entry) {
                None => prop_assert_eq!(&shown[i], &None, "block {} is no list item", i),
                Some(style) => {
                    let text = shown[i].as_deref().unwrap_or("");
                    prop_assert!(
                        shows(style, numbers[i], text),
                        "block {} of {:?} shows {:?}, not {} as {:?}",
                        i, entries, text, numbers[i], style
                    );
                }
            }
        }
    }

    #[test]
    fn a_list_items_accessible_marker_is_the_marker_it_shows(
        entries in entries(1..12),
    ) {
        let doc = listed(&entries);
        let shown = markers(&mut laid(&doc), &doc);
        let mut host = TestHost::new(doc);
        let snapshot = host.a11y_snapshot();
        for (block, marker) in shown.iter().enumerate() {
            let first = snapshot.runs.iter().find(|run| run.block == block);
            prop_assert_eq!(first.and_then(|run| run.marker.clone()), marker.clone(), "block {}", block);
            let rest = snapshot.runs.iter().filter(|run| run.block == block).skip(1);
            for run in rest {
                prop_assert_eq!(&run.marker, &None);
            }
        }
    }
}

fn reshaped(doc: &mut Document, entries: &[Entry]) {
    for (i, wanted) in blocks_of(entries).into_iter().enumerate() {
        if doc.block(i).unwrap().block != wanted {
            doc.set_block_type(i, wanted).unwrap();
        }
    }
}

proptest! {
    #![proptest_config(props::config(128))]

    #[test]
    fn after_items_are_retyped_removed_and_added_the_numbers_are_a_fresh_layouts(
        start in entries(1..16),
        edits in prop::collection::vec((any::<usize>(), entry(), 0u8..3), 1..6),
    ) {
        let mut doc = listed(&start);
        let mut layout = laid(&doc);
        markers(&mut layout, &doc);
        let mut now = start;
        for (at, entry, how) in edits {
            let at = at % now.len();
            match how {
                0 => now[at] = entry,
                1 if now.len() > 1 => {
                    now.remove(at);
                    let gone = match at.checked_sub(1) {
                        Some(before) => doc.block(before).unwrap().range.end..doc.block(at).unwrap().range.end,
                        None => 1..doc.block(1).unwrap().range.start + 1,
                    };
                    doc.delete(gone).unwrap();
                }
                _ => {
                    now.insert(at + 1, entry);
                    let end = doc.block(at).unwrap().range.end;
                    doc.split_block(end, BlockType::Paragraph).unwrap();
                }
            }
            now = nested(now);
            reshaped(&mut doc, &now);
            layout.sync(&doc);
            let got = markers(&mut layout, &doc);
            prop_assert_eq!(&got, &markers(&mut laid(&doc), &doc), "{:?}", now);
            let numbers = expected_numbers(&now);
            for (i, entry) in now.iter().enumerate() {
                if let Some(style) = style_for(entry) {
                    let text = got[i].as_deref().unwrap_or("");
                    prop_assert!(shows(style, numbers[i], text), "block {} of {:?} shows {:?}", i, now, text);
                }
            }
        }
    }
}

#[test]
fn every_number_from_zero_past_roman_numerals_shows_in_each_style() {
    let mut doc = document(&[(BlockType::ordered(0), "item")]);
    let mut layout = laid(&doc);
    for number in 0..=4100u32 {
        for marker in NUMBERS {
            let block = Block::from(BlockType::ordered(0))
                .with_attr(builtin::START, i64::from(number))
                .with_attr(builtin::MARKER, marker);
            doc.set_block_type(0, block).unwrap();
            layout.sync(&doc);
            let text = markers(&mut layout, &doc)[0].clone().unwrap();
            assert!(
                shows(marker, number, &text),
                "{number} as {marker:?} shows {text}"
            );
        }
    }
}
