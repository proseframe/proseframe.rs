#![allow(unreachable_pub)]
#![allow(dead_code)]

use proseframe::extension::layout::{Affinity, DocumentLayout};
use proseframe::extension::shaper::Shaper;
use proseframe::model::Contents;
use proseframe::view::Rect;

const SLACK: f32 = 0.01;

pub fn rows_tile(
    layout: &mut DocumentLayout,
    doc: &Contents,
    shaper: &dyn Shaper,
) -> Result<(), String> {
    for block in 0..doc.block_count() {
        let chars = doc.block_text(block).map_or(0, |t| t.chars().count());
        let laid_out = layout.ensure_block(doc, block, shaper);
        let mut at = 0;
        for (k, f) in laid_out.fragments.iter().enumerate() {
            if f.char_range.start != at {
                return Err(format!(
                    "block {block} row {k} starts at {} after the previous ended at {at}: {:?}",
                    f.char_range.start, laid_out.fragments
                ));
            }
            if f.xs.len() != f.char_range.len() + 1 {
                return Err(format!(
                    "block {block} row {k} has {} xs for {} characters",
                    f.xs.len(),
                    f.char_range.len()
                ));
            }
            if f.xs
                .windows(2)
                .any(|w| w[1].is_nan() || w[1] < w[0] - SLACK)
            {
                return Err(format!("block {block} row {k} goes backwards: {:?}", f.xs));
            }
            at = f.char_range.end + usize::from(f.hard_break);
        }
        if at != chars && !(chars == 0 && laid_out.fragments.len() <= 1) {
            return Err(format!(
                "block {block}'s rows end at {at} of {chars} characters: {:?}",
                laid_out.fragments
            ));
        }
    }
    Ok(())
}

pub fn carets_round_trip(
    layout: &mut DocumentLayout,
    doc: &Contents,
    shaper: &dyn Shaper,
) -> Result<(), String> {
    for block in 0..doc.block_count() {
        let Some(info) = doc.block(block) else {
            continue;
        };
        let first = info.range.start + 1;
        let last = info.range.end - 1;
        for pos in first..=last {
            for affinity in [Affinity::Downstream, Affinity::Upstream] {
                caret_round_trip(layout, doc, pos, affinity, shaper)?;
            }
            if pos < last {
                let from = layout.bounds_for_caret(doc, pos, Affinity::Downstream, shaper);
                let to = layout.bounds_for_caret(doc, pos + 1, Affinity::Upstream, shaper);
                if (from.y - to.y).abs() > SLACK {
                    continue;
                }
                let rects = layout.rects_for_range(
                    doc,
                    proseframe::model::Range::new(pos, pos + 1),
                    shaper,
                );
                let (left, right) = (from.x.min(to.x), from.x.max(to.x));
                let covers = rects.len() == 1
                    && (rects[0].y - from.y).abs() <= SLACK
                    && (rects[0].x - left).abs() <= SLACK
                    && (rects[0].x + rects[0].width - right).abs() <= SLACK;
                if !covers {
                    return Err(format!(
                        "the selection {pos}..{} is {rects:?}, not the span between its carets \
                         ({}, {}) .. ({}, {})",
                        pos + 1,
                        from.x,
                        from.y,
                        to.x,
                        to.y
                    ));
                }
            }
        }
    }
    Ok(())
}

pub fn caret_round_trip(
    layout: &mut DocumentLayout,
    doc: &Contents,
    pos: usize,
    affinity: Affinity,
    shaper: &dyn Shaper,
) -> Result<Rect, String> {
    let caret = layout.bounds_for_caret(doc, pos, affinity, shaper);
    let block = layout.caret_row(doc, pos, affinity, shaper).block;
    let place = layout.block_place(block);
    if caret.x < place.x - SLACK || caret.x > place.x + place.width + SLACK {
        return Ok(caret);
    }
    let (hit, hit_affinity) = layout.hit_test(doc, caret.x, caret.y + caret.height / 2.0, shaper);
    let back = layout.bounds_for_caret(doc, hit, hit_affinity, shaper);
    let first = doc.block(block).map_or(0, |info| info.range.start + 1);
    let swallowed = affinity == Affinity::Upstream
        && hit + 1 == pos
        && (back.y - caret.y).abs() <= SLACK
        && hit >= first
        && doc
            .block_text(block)
            .and_then(|text| text.chars().nth(hit - first))
            .is_some_and(char::is_whitespace);
    if !swallowed && ((back.x - caret.x).abs() > SLACK || (back.y - caret.y).abs() > SLACK) {
        return Err(format!(
            "the caret at {pos} ({affinity:?}) is at ({}, {}); hit back there it is {hit} \
             ({hit_affinity:?}), drawn at ({}, {})",
            caret.x, caret.y, back.x, back.y
        ));
    }
    Ok(caret)
}

pub fn distinct_carets(
    layout: &mut DocumentLayout,
    doc: &Contents,
    shaper: &dyn Shaper,
) -> Result<(), String> {
    for block in 0..doc.block_count() {
        let laid_out = layout.ensure_block(doc, block, shaper);
        for (k, f) in laid_out.fragments.iter().enumerate() {
            if f.xs.windows(2).any(|w| w[1] - w[0] <= SLACK) {
                return Err(format!(
                    "block {block} row {k} has carets on top of each other: {:?}",
                    f.xs
                ));
            }
        }
    }
    Ok(())
}
