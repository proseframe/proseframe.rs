use std::cell::Cell;
use std::rc::Rc;

use proseframe::adapter::front_end::a11y::text_runs;
use proseframe::engine::drawn::{DrawnRun, DrawnText};
use proseframe::extension::layout::{Affinity, DocumentLayout};
use proseframe::extension::{BlockParts, Part, PartsBlock};
use proseframe::model::{BlockType, Contents, Document, Mark, MarkSpec, Range, Schema};
use proseframe::view::MonoShaper;
use proseframe::view::test_host::TestHost;

use crate::view::view_rig::SHAPER;
use crate::view::view_rig::docs::document_of;

const EDITH: &str = "Edith said the ferry left the pier before the tide turned. ";
const JULES: &str = "Jules said it waited for the last of the cars to board. ";
const AGAIN: &str = "Edith said that was not how she remembered it at all.";
const HEADER: f32 = 30.0;

struct Speakers {
    asked: Rc<Cell<usize>>,
}

impl BlockParts for Speakers {
    fn parts(&self, block: &PartsBlock<'_>) -> Vec<Part> {
        self.asked.set(self.asked.get() + 1);
        let runs = block.document.block_runs(block.index).unwrap_or_default();
        let mut out = Vec::new();
        let (mut at, mut last) = (0, None);
        for run in runs.iter() {
            let jules = run.formatting.iter().any(|mark| mark.name == "jules");
            if last != Some(jules) {
                out.push(Part::at(at, HEADER).with_key(out.len() as u64));
                last = Some(jules);
            }
            at += run.len();
        }
        out
    }
}

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("jules")).unwrap();
    schema
}

fn turns(paragraphs: &[&str]) -> Document {
    let blocks: Vec<(BlockType, &str)> = paragraphs
        .iter()
        .map(|text| (BlockType::Paragraph, *text))
        .collect();
    let mut doc = document_of(schema(), &blocks);
    let mut start = 1;
    for text in paragraphs {
        if let Some(at) = text.find(JULES) {
            let from = start + text[..at].chars().count();
            doc.set_mark(
                from..from + JULES.chars().count(),
                &Mark::flag("jules"),
                true,
            )
            .unwrap();
        }
        start += text.chars().count() + 1;
    }
    doc.take_changes();
    doc
}

fn spoken() -> String {
    format!("{EDITH}{JULES}{AGAIN}")
}

fn cuts() -> [usize; 2] {
    let a = EDITH.chars().count();
    [a, a + JULES.chars().count()]
}

fn host(paragraphs: &[&str]) -> (TestHost, Rc<Cell<usize>>) {
    let asked = Rc::new(Cell::new(0));
    let mut host = TestHost::new(turns(paragraphs));
    host.layout.set_block_parts(
        "speakers",
        Rc::new(Speakers {
            asked: asked.clone(),
        }),
    );
    host.prepare();
    (host, asked)
}

fn row_tops(layout: &mut DocumentLayout, block: usize) -> Vec<f32> {
    let top = layout.block_top(block);
    let laid = layout.block_layout(block).expect("laid out").clone();
    (0..laid.rows())
        .map(|row| top + laid.text_y + laid.row_top(row))
        .collect()
}

#[test]
fn each_part_is_laid_out_as_a_paragraph_of_its_own_below_its_header_room() {
    let (mut host, _) = host(&[&spoken()]);
    let mut apart = TestHost::new(turns(&[EDITH, JULES, AGAIN]));
    apart.prepare();

    let laid = host.layout.block_layout(0).unwrap().clone();
    let mut rows = Vec::new();
    let mut tops = Vec::new();
    for block in 0..3 {
        let reference = apart.layout.block_layout(block).unwrap().clone();
        let shift = [0, cuts()[0], cuts()[1]][block];
        for frag in &reference.fragments {
            rows.push((
                frag.char_range.start + shift..frag.char_range.end + shift,
                frag.xs.clone(),
            ));
        }
        let lift = HEADER * (block + 1) as f32;
        tops.extend(row_tops(&mut apart.layout, block).iter().map(|y| y + lift));
    }
    let got: Vec<_> = laid
        .fragments
        .iter()
        .map(|frag| (frag.char_range.clone(), frag.xs.clone()))
        .collect();
    assert_eq!(got, rows);
    assert_eq!(row_tops(&mut host.layout, 0), tops);
    let apart_height: f32 = (0..3).map(|i| apart.layout.block_height(i)).sum();
    assert_eq!(host.layout.block_height(0), apart_height + 3.0 * HEADER);

    let headers = host.layout.headers_in(0.0..f32::MAX);
    let firsts: Vec<f32> = laid
        .parts
        .iter()
        .map(|part| row_tops(&mut host.layout, 0)[part.first_row])
        .collect();
    let placed: Vec<(u64, usize, f32, f32)> = headers
        .iter()
        .map(|h| (h.key, h.position, h.rect.height, h.rect.bottom()))
        .collect();
    assert_eq!(
        placed,
        vec![
            (0, 1, HEADER, firsts[0]),
            (1, 1 + cuts()[0], HEADER, firsts[1]),
            (2, 1 + cuts()[1], HEADER, firsts[2]),
        ]
    );
}

#[test]
fn a_mark_added_or_removed_with_no_letter_changed_asks_the_blocks_parts_again_and_lays_it_out_again()
 {
    let (mut host, asked) = host(&[&format!("{EDITH}{AGAIN}"), "after"]);
    let from = 1 + EDITH.chars().count();
    let laid = |host: &TestHost| host.layout.block_layout(0).unwrap().clone();
    let offsets = |host: &TestHost| -> Vec<usize> {
        laid(host).parts.iter().map(|part| part.offset).collect()
    };
    let one = (offsets(&host), laid(&host).height);
    assert_eq!(one.0, vec![0]);
    host.select(from, from + 5);
    for (on, parts) in [(true, vec![0, from - 1, from + 4]), (false, one.0.clone())] {
        let (before, generation) = (asked.get(), laid(&host).generation);
        host.editor
            .execute(proseframe::engine::Command::ToggleFormat(Mark::flag(
                "jules",
            )))
            .unwrap();
        host.prepare();
        let marked = host
            .editor
            .document()
            .block_runs(0)
            .unwrap()
            .iter()
            .any(|run| run.formatting.iter().any(|mark| mark.name == "jules"));
        assert_eq!(marked, on);
        assert_eq!(
            asked.get() - before,
            1,
            "asked again, about this block alone"
        );
        assert!(laid(&host).generation > generation, "laid out again");
        assert_eq!(offsets(&host), parts);
    }
    assert_eq!(laid(&host).height, one.1);
}

#[test]
fn a_part_at_offset_zero_holds_its_header_room_above_the_blocks_first_row() {
    let (mut host, _) = host(&[EDITH, "after"]);
    let mut plain = TestHost::new(turns(&[EDITH, "after"]));
    plain.prepare();
    let laid = host.layout.block_layout(0).unwrap().clone();
    assert_eq!(laid.parts.len(), 1);
    assert_eq!((laid.parts[0].offset, laid.parts[0].first_row), (0, 0));
    let first = row_tops(&mut host.layout, 0)[0];
    assert_eq!(first, row_tops(&mut plain.layout, 0)[0] + HEADER);
    assert_eq!(
        host.layout.block_height(0),
        plain.layout.block_height(0) + HEADER
    );
    assert_eq!(host.layout.block_top(1), plain.layout.block_top(1) + HEADER);
    let headers: Vec<_> = host
        .layout
        .headers_in(0.0..f32::MAX)
        .into_iter()
        .filter(|header| header.block == 0)
        .collect();
    let [header] = headers.as_slice() else {
        panic!("one header room: {headers:?}");
    };
    assert_eq!((header.position, header.rect.height), (1, HEADER));
    assert_eq!(header.rect.bottom(), first);
    let (at, _) = host.layout.hit_test(
        host.editor.document(),
        header.rect.x + 1.0,
        header.rect.y + 1.0,
        &SHAPER,
    );
    assert_eq!(at, 1);
}

#[test]
fn the_caret_walks_across_a_break_as_through_one_paragraphs_text() {
    let (mut host, _) = host(&[&spoken()]);
    let cut = 1 + cuts()[0];
    host.select(cut - 1, cut - 1);
    host.key("right");
    assert_eq!(host.selection(), (cut, cut), "no stop of its own");
    host.key("right");
    assert_eq!(host.selection(), (cut + 1, cut + 1));
    host.key("left");
    host.key("left");
    assert_eq!(host.selection(), (cut - 1, cut - 1));

    let laid = host.layout.block_layout(0).unwrap().clone();
    let second = laid.parts[1].first_row;
    let tops = row_tops(&mut host.layout, 0);
    let below = host
        .layout
        .caret_row(host.editor.document(), cut, Affinity::Downstream, &SHAPER);
    assert_eq!((below.row, below.y), (second, tops[second]));
    let above = host
        .layout
        .caret_row(host.editor.document(), cut, Affinity::Upstream, &SHAPER);
    assert_eq!(above.row, second - 1);

    host.select(cut + 3, cut + 3);
    host.key("up");
    let (_, head) = host.selection();
    let up = host
        .layout
        .caret_row(host.editor.document(), head, Affinity::Downstream, &SHAPER);
    assert_eq!(up.row, second - 1);
    host.key("down");
    assert_eq!(host.selection(), (cut + 3, cut + 3));

    let rows: Vec<usize> = host
        .layout
        .range_rows(
            host.editor.document(),
            Range::new(cut - 4, cut + 4),
            &SHAPER,
        )
        .iter()
        .map(|row| row.row.row)
        .collect();
    assert_eq!(rows, vec![second - 1, second]);
}

#[test]
fn a_point_in_a_header_room_lands_on_the_first_row_below_it_at_the_points_x() {
    let (mut host, _) = host(&[&spoken()]);
    let headers = host.layout.headers_in(0.0..f32::MAX);
    for header in &headers {
        let row = host.layout.caret_row(
            host.editor.document(),
            header.position,
            Affinity::Downstream,
            &SHAPER,
        );
        for y in [header.rect.y + 1.0, header.rect.bottom() - 1.0] {
            let (at, _) = host
                .layout
                .hit_test(host.editor.document(), row.x + 1.0, y, &SHAPER);
            assert_eq!(at, header.position, "{header:?} at {y}");
            let (at, _) = host
                .layout
                .hit_test(host.editor.document(), row.x + 31.0, y, &SHAPER);
            assert_eq!(at, header.position + 3, "{header:?} at {y}");
        }
    }
}

#[test]
fn a_reveal_scrolls_to_where_a_part_below_its_header_is_drawn() {
    let filler: Vec<String> = (0..60).map(|i| format!("paragraph {i}")).collect();
    let mut paragraphs: Vec<&str> = filler.iter().map(String::as_str).collect();
    let text = spoken();
    paragraphs.push(&text);
    let (mut host, _) = host(&paragraphs);
    let last = paragraphs.len() - 1;
    let pos = host.block_start(last).unwrap() + cuts()[1];
    host.select(pos, pos);
    host.reveal_caret();
    let prepared = host.prepare();
    let caret =
        host.layout
            .bounds_for_caret(host.editor.document(), pos, Affinity::Downstream, &SHAPER);
    let header = host
        .layout
        .headers_in(0.0..f32::MAX)
        .into_iter()
        .find(|h| h.position == pos)
        .expect("the third part's header");
    assert_eq!(caret.y, header.rect.bottom());
    let viewport = prepared.frame.viewport;
    assert!(
        viewport.y <= caret.y && caret.bottom() <= viewport.bottom(),
        "{caret:?} in {viewport:?}"
    );
}

#[test]
fn a_blocks_estimated_height_counts_its_parts_and_headers_before_it_is_shaped() {
    let text = spoken();
    let doc = turns(&["before", &text, "after"]);
    let estimate = |parts: bool| {
        let mut layout = DocumentLayout::new(TestHost::typography());
        layout.set_width(420.0);
        if parts {
            layout.set_block_parts(
                "speakers",
                Rc::new(Speakers {
                    asked: Rc::default(),
                }),
            );
        }
        layout.sync(&doc);
        assert_eq!(layout.measured_count(), 0);
        let estimated = (layout.block_height(1), layout.block_top(2));
        layout.layout_all(&doc, &MonoShaper { advance: 4.8 });
        (estimated, (layout.block_height(1), layout.block_top(2)))
    };
    let (one, _) = estimate(false);
    let (estimated, laid) = estimate(true);
    assert!(
        estimated.0 >= one.0 + 3.0 * HEADER,
        "{estimated:?} against {one:?}"
    );
    assert_eq!(estimated, laid);
}

#[test]
fn assistive_technology_reads_one_paragraph_with_its_rows_where_they_are_drawn() {
    let (mut host, _) = host(&[&spoken(), "after"]);
    let prepared = host.prepare();
    let runs: Vec<_> = text_runs(&prepared.blocks)
        .into_iter()
        .filter(|run| run.block == 0)
        .collect();
    let read: String = runs.iter().map(|run| run.value.as_str()).collect();
    assert_eq!(read, format!("{}\n", spoken()));
    assert_eq!(
        runs.iter().filter(|run| run.value.ends_with('\n')).count(),
        1
    );
    let laid = host.layout.block_layout(0).unwrap().clone();
    let headers = host.layout.headers_in(0.0..f32::MAX);
    let first = runs[0].geometry.as_ref().expect("a laid-out row").bounds.y;
    for (part, header) in laid.parts.iter().zip(&headers) {
        let run = runs
            .iter()
            .find(|run| run.row == part.first_row)
            .expect("a run on the part's first row");
        let y = run.geometry.as_ref().expect("a laid-out row").bounds.y;
        assert_eq!(y - first, header.rect.bottom() - headers[0].rect.bottom());
    }
}

#[test]
fn a_copy_over_the_parts_writes_the_stored_paragraph() {
    let (mut host, _) = host(&[&spoken()]);
    host.select(1, 1 + spoken().chars().count());
    let copied = host.key("cmd-c").clipboard;
    assert_eq!(copied.as_deref(), Some(spoken().as_str()));
}

#[test]
fn a_typed_key_asks_about_and_lays_out_only_its_block() {
    let text = spoken();
    let paragraphs = vec![text.as_str(); 40];
    let (mut host, asked) = host(&paragraphs);
    host.layout.layout_all(host.editor.document(), &SHAPER);
    let pos = host.block_start(20).unwrap() + cuts()[0] + 3;
    host.select(pos, pos);
    host.prepare();
    let (before, laid_before) = (asked.get(), host.layout.layouts_performed());
    assert!(host.type_text("x"));
    host.prepare();
    assert_eq!(asked.get() - before, 1);
    assert_eq!(host.layout.layouts_performed() - laid_before, 1);
}

struct Drawing(DrawnRun);

impl DrawnText for Drawing {
    fn runs(&self, _: &Contents) -> Vec<DrawnRun> {
        vec![self.0.clone()]
    }
}

fn parts_read(drawn: impl Fn(usize) -> DrawnRun) -> Vec<String> {
    let said = "Edith said the ferry left the pier before the tide turned";
    let (mut host, _) = host(&[&format!("{said}{JULES}")]);
    let at = 1 + said.chars().count();
    host.editor
        .set_drawn_text("drawn", Rc::new(Drawing(drawn(at))));
    host.prepare();
    let laid = host.layout.block_layout(0).unwrap().clone();
    let firsts: Vec<usize> = laid.parts.iter().map(|part| part.first_row).collect();
    firsts
        .iter()
        .enumerate()
        .map(|(i, &first)| {
            let end = firsts.get(i + 1).copied().unwrap_or(laid.rows());
            laid.fragments
                .iter()
                .filter(|frag| (first..end).contains(&frag.row))
                .map(|frag| &laid.text[frag.byte_range.clone()])
                .collect()
        })
        .collect()
}

#[test]
fn a_shown_words_extra_letters_at_a_break_stay_with_the_word_in_the_part_above() {
    let parts = parts_read(|at| DrawnRun::in_place_of(Range::new(at - 6, at), "turned."));
    assert!(parts[0].ends_with("tide turned."), "{parts:?}");
    assert!(parts[1].starts_with("Jules said"), "{parts:?}");
}

#[test]
fn a_run_drawn_at_a_break_is_laid_out_at_the_start_of_the_part_below() {
    let parts = parts_read(|at| DrawnRun::new(at, "\u{bb}"));
    assert!(parts[0].ends_with("tide turned"), "{parts:?}");
    assert!(parts[1].starts_with("\u{bb}Jules said"), "{parts:?}");
}

struct Split {
    asked: Rc<std::cell::RefCell<Vec<usize>>>,
}

const SPLIT: &str = "split";

impl BlockParts for Split {
    fn parts(&self, block: &PartsBlock<'_>) -> Vec<Part> {
        self.asked.borrow_mut().push(block.index);
        block
            .document
            .object_get(&[SPLIT, "at"])
            .and_then(|value| usize::try_from(value.as_int()?).ok())
            .map(|at| vec![Part::at(at, HEADER)])
            .unwrap_or_default()
    }

    fn objects(&self) -> Vec<String> {
        vec![SPLIT.to_owned()]
    }
}

#[test]
fn a_side_object_the_parts_read_asks_every_blocks_parts_again_when_it_changes() {
    let asked = Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut host = TestHost::new(turns(&[EDITH, JULES, AGAIN]));
    host.layout.set_block_parts(
        "split",
        Rc::new(Split {
            asked: asked.clone(),
        }),
    );
    host.editor.document_mut().create_object(SPLIT).unwrap();
    host.prepare();
    let offsets = |host: &TestHost| -> Vec<Vec<usize>> {
        (0..3)
            .map(|block| {
                let laid = host.layout.block_layout(block).unwrap();
                laid.parts.iter().map(|part| part.offset).collect()
            })
            .collect()
    };
    assert_eq!(offsets(&host), vec![Vec::<usize>::new(); 3]);
    asked.borrow_mut().clear();
    host.editor
        .document_mut()
        .object_put(&[SPLIT, "at"], 6_i64)
        .unwrap();
    host.prepare();
    let mut blocks = asked.borrow().clone();
    blocks.sort_unstable();
    blocks.dedup();
    assert_eq!(blocks, [0, 1, 2]);
    assert_eq!(offsets(&host), vec![vec![6]; 3]);
    asked.borrow_mut().clear();
    host.editor
        .document_mut()
        .create_object("elsewhere")
        .unwrap();
    host.prepare();
    assert!(asked.borrow().is_empty(), "{:?}", asked.borrow());
}
