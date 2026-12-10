use crate::view::common::Laid;
use std::rc::Rc;

use proseframe::engine::drawn::{DrawnPreview, TextEnd};
use proseframe::engine::{ClipboardPayload, Command, Granularity};
use proseframe::extension::PointerInput;
use proseframe::extension::layout::Affinity;
use proseframe::model::{BlockType, Contents, Document, Mark, Range, builtin, testing};
use proseframe::view::MonoShaper;
use proseframe::view::test_host::TestHost;

use crate::view::drawn_common::{DRAWN, EmptySlots, LEN, P, document};

const MONO: MonoShaper = MonoShaper { advance: 10.0 };

fn hello() -> Document {
    let mut doc = testing::fresh();
    doc.insert(1, "Hello world.").unwrap();
    testing::without_history(&mut doc)
}

fn host_over(doc: Document, column: f32) -> TestHost {
    let mut host = TestHost::new(doc);
    host.size = (column + 2.0 * TestHost::typography().padding, 600.0);
    host.prepare();
    host
}

fn preview(at: TextEnd, text: &str) -> Option<DrawnPreview> {
    Some(DrawnPreview::new(at, text))
}

fn laid_text(host: &mut TestHost, block: usize) -> String {
    host.prepare();
    host.layout.block_layout(block).unwrap().text.clone()
}

fn copy(host: &mut TestHost) -> ClipboardPayload {
    let outcome = host.editor.execute(Command::Copy).unwrap();
    outcome.clipboard().cloned().expect("a copy")
}

#[test]
fn a_preview_takes_its_marks_and_wraps_as_text() {
    let mut host = host_over(hello(), 150.0);
    host.editor.set_drawn_preview(Some(
        DrawnPreview::new(TextEnd::at(7), "Desmond and Matthews 2016 ")
            .with_marks([Mark::flag(builtin::BOLD)]),
    ));
    host.prepare();
    let layout = host.layout.block_layout(0).unwrap().clone();
    let mut byte = 0;
    let mut bold = String::new();
    for run in &layout.runs {
        if run.bold {
            bold.push_str(&layout.text[byte..byte + run.len]);
        }
        byte += run.len;
    }
    assert_eq!(bold, "Desmond and Matthews 2016 ");
    assert!(layout.fragments.len() >= 3, "{:?}", layout.fragments);
    let mut stored = hello();
    stored.insert(7, "Desmond and Matthews 2016 ").unwrap();
    let plain = host_over(stored, 150.0);
    let plain = plain.layout.block_layout(0).unwrap().clone();
    let rows = |l: &proseframe::extension::layout::BlockLayout| -> Vec<std::ops::Range<usize>> {
        l.fragments.iter().map(|f| f.char_range.clone()).collect()
    };
    assert_eq!(rows(&layout), rows(&plain));
}

#[test]
fn a_preview_stands_at_any_caret_position() {
    let mut doc = testing::fresh();
    doc.insert(1, "one two").unwrap();
    doc.split_block(8, BlockType::Paragraph).unwrap();
    doc.split_block(9, BlockType::Paragraph).unwrap();
    doc.insert(10, "item").unwrap();
    doc.set_mark(Range::new(1, 4), &Mark::flag(builtin::BOLD), true)
        .unwrap();
    let doc = testing::without_history(&mut doc);
    let mut host = host_over(doc, 400.0);
    host.select(10, 10);
    host.editor
        .execute(Command::ToggleList(builtin::BULLET_ITEM.into()))
        .unwrap();
    let cases = [
        (TextEnd::at(1), 0, "[P]one two"),
        (TextEnd::at(3), 0, "on[P]e two"),
        (TextEnd::at(8), 0, "one two[P]"),
        (TextEnd::at(9), 1, "[P]"),
        (TextEnd::at(12), 2, "it[P]em"),
    ];
    for (at, block, laid) in cases {
        host.editor.set_drawn_preview(preview(at, "[P]"));
        assert_eq!(laid_text(&mut host, block), laid, "{at:?}");
        assert_eq!(host.editor.drawn_preview().unwrap().at, at);
    }
    host.select(9, 9);
    host.editor
        .execute(Command::InsertTable {
            rows: 1,
            cols: 2,
            header_row: false,
        })
        .unwrap();
    host.editor.set_drawn_preview(None);
    let cell = host.editor.selection().head();
    let index = host.editor.document().block_at(cell - 1).index;
    host.editor
        .set_drawn_preview(preview(TextEnd::at(cell), "[P]"));
    assert_eq!(laid_text(&mut host, index), "[P]", "in an empty cell");
    assert!(host.editor.document().cell_of(cell - 1).is_some());

    for at in [0, host.editor.document().len() + 1] {
        host.editor
            .set_drawn_preview(preview(TextEnd::at(at), "[P]"));
        assert!(host.editor.drawn_preview().is_none(), "{at}");
    }
    host.editor.set_drawn_preview(preview(TextEnd::at(1), ""));
    assert!(host.editor.drawn_preview().is_none(), "an empty preview");
}

#[test]
fn a_preview_stands_inside_an_inline_container_and_among_a_runs_characters() {
    let slots = EmptySlots::new();
    let mut host = host_over(document(), 400.0);
    host.editor.set_drawn_text("slots", slots.rc());
    let s = '\u{fffc}';
    let cases = [
        (
            TextEnd::at(P),
            format!("As shown {s}{s}{s}[P]{DRAWN}{s}{s}{s}."),
        ),
        (
            TextEnd::new(P, 7),
            format!("As shown {s}{s}{s}Desmond[P] 2016{s}{s}{s}."),
        ),
        (
            TextEnd::new(P, LEN),
            format!("As shown {s}{s}{s}{DRAWN}[P]{s}{s}{s}."),
        ),
        (
            TextEnd::at(P + 1),
            format!("As shown {s}{s}{s}{DRAWN}{s}[P]{s}{s}."),
        ),
        (
            TextEnd::new(P, 99),
            format!("As shown {s}{s}{s}{DRAWN}[P]{s}{s}{s}."),
        ),
        (
            TextEnd::new(4, 3),
            format!("As [P]shown {s}{s}{s}{DRAWN}{s}{s}{s}."),
        ),
    ];
    for (at, laid) in cases {
        host.editor.set_drawn_preview(preview(at, "[P]"));
        assert_eq!(laid_text(&mut host, 0), laid, "{at:?}");
    }
    host.editor
        .set_drawn_preview(preview(TextEnd::new(P, 7), "[P]"));
    host.prepare();
    let layout = host.layout.block_layout(0).unwrap().clone();
    assert_eq!(layout.layout_offset(12, 7), 19, "its place: before it");
    assert_eq!(layout.layout_offset(12, 8), 23, "the next offset: after it");
    assert_eq!(layout.layout_offset(12, LEN), 27);
    assert_eq!(layout.laid_char(12), 27, "the slot's close token");
    assert_eq!(layout.block_offset(20), (12, 7), "among the preview's");
    assert_eq!(layout.block_offset(22), (12, 7), "after it");
    assert_eq!(layout.block_offset(23), (12, 8));
    assert_eq!(layout.block_offset(30), (15, 0), "the full stop");
    assert_eq!(layout.preview_laid(), Some(19..22));
}

#[test]
fn a_preview_is_no_place_for_the_caret() {
    let mut host = host_over(hello(), 400.0);
    let walk = |host: &mut TestHost| {
        host.select(1, 1);
        let mut heads = vec![host.editor.selection_ends().1];
        for _ in 0..14 {
            host.key("right");
            heads.push(host.editor.selection_ends().1);
        }
        heads
    };
    let before = walk(&mut host);
    host.editor
        .set_drawn_preview(preview(TextEnd::at(7), "(Desmond 2016) "));
    assert_eq!(walk(&mut host), before, "the same stops");
    host.select(7, 7);
    host.prepare();
    let at = host.prepare().decorations.caret.unwrap().x;
    host.key("right");
    let after = host.prepare().decorations.caret.unwrap().x;
    assert_eq!(after - at, 160.0, "past the preview and the w");

    host.select(3, 10);
    let selection = host.editor.selection();
    host.editor
        .set_drawn_preview(preview(TextEnd::at(5), "xyz"));
    assert_eq!(host.editor.selection(), selection);
    host.editor.set_drawn_preview(None);
    assert_eq!(host.editor.selection(), selection);

    host.editor
        .set_drawn_preview(preview(TextEnd::at(7), "(Desmond 2016) "));
    host.prepare();
    let row = host.layout.caret_row_at(
        host.editor.document(),
        TextEnd::at(7),
        Affinity::Downstream,
        &MONO,
    );
    for dx in [3.0, 75.0, 145.0] {
        let point = (row.x + dx, row.y + row.line_height / 2.0);
        host.pointer(PointerInput::down(point));
        host.pointer(PointerInput::up(point));
        assert_eq!(host.editor.selection_ends().1, TextEnd::at(7), "{dx}");
    }
}

#[test]
fn a_preview_is_not_copied_read_stored_or_undone() {
    let mut host = host_over(hello(), 400.0);
    let mark = host.editor.document().change_mark();
    let depth = host.editor.document().undo_depth();
    host.editor
        .set_drawn_preview(preview(TextEnd::at(7), "(Desmond 2016) "));
    host.prepare();
    assert_eq!(host.editor.document().change_mark(), mark);
    assert_eq!(
        host.editor.document().block_text(0).unwrap(),
        "Hello world."
    );
    assert_eq!(host.editor.document().undo_depth(), depth);
    let reloaded = testing::reload_with_schema(
        host.editor.document_mut(),
        proseframe::model::Schema::builtin(),
    );
    assert_eq!(reloaded.block_text(0).unwrap(), "Hello world.");

    host.select(1, 13);
    let payload = copy(&mut host);
    assert_eq!(payload.text, "Hello world.");
    assert!(!payload.html.clone().unwrap_or_default().contains("Desmond"));
    let fragment = payload.fragment.clone().unwrap();
    assert!(
        !fragment
            .plain_text(host.editor.document().schema())
            .contains("Desmond")
    );

    let snapshot = host.a11y_snapshot();
    let read: String = snapshot.runs.iter().map(|run| run.value.as_str()).collect();
    assert_eq!(read, "Hello world.");
    assert!(snapshot.runs.iter().all(|run| run.drawn.is_empty()));
    let after = snapshot
        .runs
        .iter()
        .find(|run| run.value.starts_with("world"))
        .expect("the text after it is a run of its own");
    assert_eq!(after.char_start, 6);
    assert_eq!(after.laid().character_positions[0], 0.0);

    host.select(1, 1);
    host.type_text("Oh, ");
    assert_eq!(host.editor.drawn_preview().unwrap().at, TextEnd::at(11));
    host.editor.execute(Command::Undo).unwrap();
    assert_eq!(
        host.editor.document().block_text(0).unwrap(),
        "Hello world."
    );
    assert_eq!(host.editor.drawn_preview().unwrap().at, TextEnd::at(7));
    assert!(!host.editor.document().can_undo());
}

#[test]
fn replacing_a_preview_asks_no_provider_and_lays_out_its_block_alone() {
    let mut doc = document();
    for n in 0..20 {
        let end = doc.len();
        doc.split_block(end, BlockType::Paragraph).unwrap();
        doc.insert(end + 1, &format!("Paragraph {n} of the test."))
            .unwrap();
    }
    let doc = testing::without_history(&mut doc);
    let slots = EmptySlots::new();
    let mut host = host_over(doc, 400.0);
    host.editor.set_drawn_text("slots", slots.rc());
    host.draw();
    let asked = slots.calls.get();
    let laid = host.layout.layouts_performed();
    let block = host.editor.document().block(5).unwrap().range;
    let at = TextEnd::at(block.start + 3);
    for query in ["D", "De", "Des", "Desm", "Desmond", "Smith", ""] {
        let before = host.layout.layouts_performed();
        host.editor
            .set_drawn_preview(preview(at, &format!("({query} 2016)")));
        host.draw();
        assert_eq!(host.layout.layouts_performed() - before, 1, "{query:?}");
    }
    assert_eq!(slots.calls.get(), asked, "no provider was asked");
    let other = host.editor.document().block(9).unwrap().range;
    let before = host.layout.layouts_performed();
    host.editor
        .set_drawn_preview(preview(TextEnd::at(other.start + 1), "(Perry 2021)"));
    host.draw();
    assert_eq!(host.layout.layouts_performed() - before, 2);
    let before = host.layout.layouts_performed();
    host.editor
        .set_drawn_preview(preview(TextEnd::at(other.start + 1), "(Perry 2021)"));
    host.draw();
    assert_eq!(host.layout.layouts_performed(), before);
    host.editor.set_drawn_preview(None);
    host.draw();
    assert_eq!(host.layout.layouts_performed() - before, 1);
    assert!(host.layout.layouts_performed() > laid);
    assert_eq!(slots.calls.get(), asked);
    assert_eq!(host.layout.block_layout(0).unwrap().drawn[0].text, DRAWN);
}

#[test]
fn an_edit_beside_a_preview_edits_the_text() {
    let mut host = host_over(hello(), 400.0);
    host.editor
        .set_drawn_preview(preview(TextEnd::at(7), "(Desmond 2016) "));
    host.select(7, 7);
    host.type_text("big ");
    assert_eq!(
        host.editor.document().block_text(0).unwrap(),
        "Hello big world."
    );
    assert_eq!(host.editor.drawn_preview().unwrap().at, TextEnd::at(11));
    assert_eq!(laid_text(&mut host, 0), "Hello big (Desmond 2016) world.");
    host.key("backspace");
    assert_eq!(
        host.editor.document().block_text(0).unwrap(),
        "Hello bigworld."
    );
    host.editor
        .execute(Command::DeleteForward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(
        host.editor.document().block_text(0).unwrap(),
        "Hello bigorld."
    );
    assert_eq!(host.editor.drawn_preview().unwrap().at, TextEnd::at(10));
}

#[test]
fn a_preview_follows_its_text_through_a_merge() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut host = host_over(hello(), 400.0);
    host.editor
        .set_drawn_preview(preview(TextEnd::at(7), "(Desmond 2016) "));
    let mut peer = host.editor.document_mut().fork().unwrap();
    peer.insert(1, "Well. ").unwrap();
    host.merge(&mut peer).unwrap();
    assert_eq!(
        host.editor.document().block_text(0).unwrap(),
        "Well. Hello world."
    );
    assert_eq!(host.editor.drawn_preview().unwrap().at, TextEnd::at(13));
    assert_eq!(laid_text(&mut host, 0), "Well. Hello (Desmond 2016) world.");
}

#[test]
fn a_preview_inside_hidden_text_is_not_drawn() {
    #[derive(Debug)]
    struct HideWorld;
    impl proseframe::engine::hidden::HiddenText for HideWorld {
        fn hidden(&self, _: &Contents) -> Vec<proseframe::engine::hidden::HiddenRange> {
            vec![proseframe::engine::hidden::HiddenRange::omitted(
                Range::new(7, 12),
            )]
        }
    }
    let mut host = host_over(hello(), 400.0);
    host.editor.set_hidden_text("world", Rc::new(HideWorld));
    host.editor
        .set_drawn_preview(preview(TextEnd::at(9), "[P]"));
    assert!(host.editor.drawn_preview().is_none());
    host.editor.remove_hidden_text("world");
    assert_eq!(host.editor.drawn_preview().unwrap().at, TextEnd::at(9));
}
